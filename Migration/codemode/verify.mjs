// The real OpenCode interpreter runs the program from PR #2. The test host
// exposes three fixed subprocess invocations and a single scratch file.
import { CodeMode, Tool } from "@opencode/codemode"
import { Effect, Schema } from "effect"
import { getEncoding } from "js-tiktoken"
import assert from "node:assert/strict"
import { spawnSync } from "node:child_process"
import { createHash } from "node:crypto"
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"

const binary = resolve(process.argv[2])
const fixture = file => readFileSync(new URL("../fixtures/" + file, import.meta.url), "utf8")
const work = mkdtempSync(join(tmpdir(), "rdgen-mode-"))
const hash = data => createHash("sha256").update(data).digest("hex")
const tokenizer = getEncoding("o200k_base")
const commands = [
  "rdgen inspect --input docs/ST-001.md --select body.sections,missing --json",
  "rdgen run --request .rdgen/job.json --json",
  "rdgen status --request .rdgen/job.json --json",
]
let calls = []
let responseBytes = 0
function execute(command) {
  assert(commands.includes(command))
  const result = spawnSync(binary, command.split(" ").slice(1), {
    cwd: work, timeout: 60000, encoding: "utf8", windowsHide: true,
  })
  assert.ifError(result.error)
  assert.equal(result.stderr, "")
  calls.push(command.split(" ")[1])
  responseBytes += Buffer.byteLength(result.stdout.trim())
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
    .replace("- **ЛРИ** — Лист регистрации изменений\n","")
    .replace("## 4.1 Сверка\n\nСверить состав комплекта с ведомостью.\n\n","")
    .replace("Проверить комплектность перед передачей документации.","Исходная цель.")
  assert(!prepared.includes("4.1 Сверка") && !prepared.includes("**ЛРИ**"))
  const input = join(work,"docs/ST-001.md")
  writeFileSync(input,prepared)
  const edited = await run("edit",readFileSync(new URL("./edit.js.txt",import.meta.url),"utf8"),
    ["inspect","write","run"])
  assert.equal(readFileSync(input,"utf8"),prepared)
  const md = readFileSync(join(work,edited.files.md.path),"utf8")
  for (const text of ["4 Порядок проверки","4.1 Сверка","**ЛРИ**","Проверить комплектность перед передачей документации."]) {
    assert.equal(md.split(text).length,2)
  }
  assert.equal(JSON.parse(execute(commands[2]).output).state,"completed")
} finally {
  rmSync(work,{force:true,recursive:true})
}
