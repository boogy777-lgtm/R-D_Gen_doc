// The real OpenCode interpreter runs the program from PR #2. The test host
// exposes a fixed allowlist of commands and a single scratch file.
import { CodeMode, Tool } from "@opencode/codemode"
import { Effect, Schema } from "effect"
import { getEncoding } from "js-tiktoken"
import assert from "node:assert/strict"
import { spawnSync } from "node:child_process"
import { createHash } from "node:crypto"
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"
import { fileURLToPath } from "node:url"

const binary = resolve(process.argv[2])
const fixture = file => readFileSync(new URL("../fixtures/" + file, import.meta.url), "utf8")
const work = mkdtempSync(join(tmpdir(), "rdgen-mode-"))
const hash = data => createHash("sha256").update(data).digest("hex")
const tokenizer = getEncoding("o200k_base")
const wmSource = "out/WM-001-source/WM-001.md"
const inspectWM = "rdgen inspect --input " + wmSource + " --json --select "
const wmScenarios = [
  {name:"wm-full",pages:{0:inspectWM + "body.appendices"}},
  {name:"wm-tables",pages:{0:inspectWM + "tables --limit 8"}},
  {name:"wm-paged",pages:{0:inspectWM + "tables --limit 4",4:inspectWM + "tables --limit 4 --cursor 4"}},
]
const commands = [
  "rdgen inspect --input docs/ST-001.md --select body.sections,missing --json",
  "rdgen run --request .rdgen/job.json --json",
  "rdgen status --request .rdgen/job.json --json",
  ...wmScenarios.flatMap(scenario => Object.values(scenario.pages)),
]
let calls = []
let responseBytes = 0
let rawReplies = []
const responseTokens = () => rawReplies.reduce((n,reply) => n + tokenizer.encode(reply).length,0)
function execute(command) {
  assert(commands.includes(command))
  const result = spawnSync(binary, command.split(" ").slice(1), {
    cwd: work, timeout: 60000, encoding: "utf8", windowsHide: true,
  })
  assert.ifError(result.error)
  assert.equal(result.stderr, "")
  calls.push(command.split(" ")[1])
  responseBytes += Buffer.byteLength(result.stdout.trim())
  rawReplies.push(result.stdout.trim())
  return { exitCode: result.status, output: result.stdout, truncated: false }
}
const shell = Tool.make({
  description: "Run an allowed rdgen command",
  input: Schema.Struct({command: Schema.String, timeout: Schema.optionalKey(Schema.Number)}),
  output: Schema.Struct({output: Schema.String, exitCode: Schema.Number, truncated: Schema.Boolean}),
  execute: ({command}) => Effect.sync(() => execute(command)),
})
const write = Tool.make({
  description: "Write the batch request",
  input: Schema.Struct({path: Schema.String, content: Schema.String}),
  output: Schema.Boolean,
  execute: ({path, content}) => Effect.sync(() => {
    assert.equal(path, ".rdgen/job.json")
    writeFileSync(join(work, path), content)
    calls.push("write")
    return true
  }),
})
const runtime = CodeMode.make({tools: {shell,write},limits:{timeoutMs:60000,maxToolCalls:4}})
async function run(scenario,program,expected) {
  calls = []
  responseBytes = 0
  rawReplies = []
  const started = performance.now()
  const result = await Effect.runPromise(runtime.execute(program))
  const ms = Math.round((performance.now() - started)*10)/10
  assert(result.ok && !result.truncated, JSON.stringify(result.error))
  assert.deepEqual(calls,expected)
  const value=result.value
  assert(value.files?.md && value.files.docx, JSON.stringify(value))
  for (const file of Object.values(value.files)) {
    assert.equal(hash(readFileSync(join(work,file.path))),file.sha256)
  }
  const compact = JSON.stringify(value)
  console.log(JSON.stringify({
    scenario,execute:1,calls,ms,responseBytes,returnedBytes:Buffer.byteLength(compact),
    responseTokensO200k:responseTokens(),
    returnedTokensO200k:tokenizer.encode(compact).length,retries:0,
  }))
  return value
}
try {
  mkdirSync(join(work,".rdgen"))
  mkdirSync(join(work,"docs"))
  const job = JSON.parse(fixture("release.json"))
  const created = await run("create",`
    const job = ${JSON.stringify(job)}
    await tools.write({path:".rdgen/job.json",content:JSON.stringify(job)})
    const output = await tools.shell({command:${JSON.stringify(commands[1])}})
    const result = JSON.parse(output.output)
    if (output.exitCode !== 0 || !result.ok) return result
    return {doc_id:result.doc_id, revision:result.revision, files:result.files}
  `,["write","run"])
  const prepared = readFileSync(join(work,created.files.md.path),"utf8")
    .replace("Проверка комплекта документации","Исходное название")
    .replace("Комплекты проектной документации.","Исходная область.")
    .replace("- **ЛРИ** — Лист регистрации изменений\n","")
    .replace("## 4.1 Сверка\n\nСверить состав комплекта с ведомостью.\n\n","")
    .replace("Проверить комплектность перед передачей документации.","Исходная цель.")
  assert(!prepared.includes("4.1 Сверка") && !prepared.includes("**ЛРИ**"))
  for (const text of ["Исходное название","Исходная область.","Исходная цель.","4 Нормативные ссылки"]) {
    assert(prepared.includes(text))
  }
  const input = join(work,"docs/ST-001.md")
  writeFileSync(input,prepared)
  const edited = await run("edit",readFileSync(new URL("./edit.js.txt",import.meta.url),"utf8"),
    ["inspect","write","run"])
  assert.equal(readFileSync(input,"utf8"),prepared)
  const check = spawnSync(process.platform === "win32" ? "python" : "python3",
    [fileURLToPath(new URL("./check_edit.py",import.meta.url)),edited.files.md.path,edited.files.docx.path],
    {cwd:work,encoding:"utf8",timeout:30000})
  assert.ifError(check.error)
  assert.equal(check.status,0,check.stderr)
  assert.equal(JSON.parse(execute(commands[2]).output).state,"completed")

  // Repeat the same six operations as individual Code Mode turns. Pass only
  // the etag between turns. The first five updates use a disposable source.
  const batch = JSON.parse(readFileSync(join(work,".rdgen/job.json"),"utf8"))
  assert.equal(batch.ops.length,6)
  calls = []
  responseBytes = 0
  rawReplies = []
  let returnedBytes = 0, returnedTokensO200k = 0, etag, elapsed = 0
  for (const [i,op] of batch.ops.entries()) {
    const last = i === batch.ops.length - 1
    const step = {
      v:1, request_id:"seq-" + i, source:{file:batch.source.file, if_match:etag}, ops:[op],
      output:last ? {...batch.output,dir:"out/ST-001-r3"} : {mode:"update",formats:["md"]},
    }
    const program = `
      const job = ${JSON.stringify(step)}
      if (!job.source.if_match) {
        const info = JSON.parse((await tools.shell({command:${JSON.stringify(commands[0])}})).output)
        if (!info.ok) return info
        job.source.if_match = info.etag
      }
      await tools.write({path:".rdgen/job.json",content:JSON.stringify(job)})
      const output = await tools.shell({command:${JSON.stringify(commands[1])}})
      const result = JSON.parse(output.output)
      if (output.exitCode !== 0 || !result.ok) return result
      if (job.output.mode === "update") return {etag:result.etag}
      return {doc_id:result.doc_id, revision:result.revision, files:result.files}
    `
    const started = performance.now()
    const result = await Effect.runPromise(runtime.execute(program))
    elapsed += performance.now() - started
    assert(result.ok && !result.truncated, JSON.stringify(result.error))
    const compact = JSON.stringify(result.value)
    returnedBytes += Buffer.byteLength(compact)
    returnedTokensO200k += tokenizer.encode(compact).length
    if (!last) {
      etag = result.value.etag
      assert(etag,compact)
      continue
    }
    assert.equal(result.value.doc_id,edited.doc_id,compact)
    assert.equal(result.value.revision,edited.revision)
    for (const ext of ["md","docx"]) {
      const file = result.value.files[ext]
      assert.equal(hash(readFileSync(join(work,file.path))),file.sha256)
      assert.equal(file.sha256,edited.files[ext].sha256)
    }
  }
  assert.deepEqual(calls,["inspect",...batch.ops.flatMap(() => ["write","run"])])
  console.log(JSON.stringify({scenario:"sequential",execute:batch.ops.length,calls,
    ms:Math.round(elapsed*10)/10,responseBytes,responseTokensO200k:responseTokens(),returnedBytes,returnedTokensO200k,retries:0}))

  // On the same WM, find a table by title, rename it and release both files.
  // Count CLI JSON separately from what Code Mode actually returns to the model.
  const seed = {
    ...job, request_id:"WM-001-source", source:{new:{type:"WM",doc_id:"WM-001"}},
    output:{mode:"draft",dir:"out/WM-001-source",formats:["md"]},
    ops:[...job.ops,...[1,2].map(n => ({
      op:"add",field:"body.appendices",value:{
        title:"Форма " + n, tables:Array.from({length:4},(_,i) => ({
          title:"Проверка " + (4*(n-1)+i+1),
          body:["| № | Параметр | Результат |","|---|---|---|",
            ...Array.from({length:16},(_,j) => "| " + (j+1) + " | Осмотр комплекта | Принято |")
          ].join("\n"),
        })),
      },
    }))],
  }
  writeFileSync(join(work,".rdgen/job.json"),JSON.stringify(seed))
  const draft = JSON.parse(execute(commands[1]).output)
  assert.equal(draft.files.md.path,wmSource)
  let baseline, fullSize
  for (const [i,{name,pages}] of wmScenarios.entries()) {
    const output = await run(name,`
      const matches = []
      const pages = ${JSON.stringify(pages)}
      let etag, cursor = 0
      while (cursor !== undefined) {
        const command = pages[cursor]
        if (!command) return {error:"INVALID_CURSOR"}
        const response = await tools.shell({command})
        const page = JSON.parse(response.output)
        if (!page.ok || !page.etag || (etag && page.etag !== etag)) return {error:"STALE_DATA"}
        etag = page.etag
        cursor = page.next_cursor
        if (page.tables) {
          for (const row of page.tables) if (row.title === "Проверка 8") matches.push(row.id)
        } else {
          const apps = page.fields["body.appendices"]
          for (let a=0;a<apps.length;a++) {
            const rows = apps[a].tables
            for (let t=0;t<rows.length;t++) {
              if (rows[t].title === "Проверка 8") matches.push("a"+(a+1)+".t"+(t+1))
            }
          }
        }
      }
      if (matches.length !== 1) return {error:"TABLE_NOT_UNIQUE"}
      const job = {
        v:1,request_id:"WM-001-${i}",source:{file:"${wmSource}",if_match:etag},
        ops:[{op:"edit",id:matches[0],value:{title:"Итоговый контроль"}}],
        output:{mode:"release",dir:"out/WM-001-${i}",formats:["md","docx"]},
      }
      await tools.write({path:".rdgen/job.json",content:JSON.stringify(job)})
      const result = JSON.parse((await tools.shell({command:${JSON.stringify(commands[1])}})).output)
      if (!result.ok) return result
      return {doc_id:result.doc_id, revision:result.revision, files:result.files}
    `,[...Object.keys(pages).map(() => "inspect"),"write","run"])
    const md = readFileSync(join(work,output.files.md.path),"utf8")
    assert(md.includes("### Таблица 8: Итоговый контроль"))
    assert(!md.includes("### Таблица 8: Проверка 8"))
    if (i === 0) {
      baseline = output.files
      fullSize = responseBytes
    } else {
      for (const ext of ["md","docx"]) assert.equal(output.files[ext].sha256,baseline[ext].sha256)
      assert(responseBytes < fullSize)
    }
  }
  assert.equal(hash(readFileSync(join(work,wmSource))),draft.files.md.sha256)
} finally {
  rmSync(work,{force:true,recursive:true})
}
