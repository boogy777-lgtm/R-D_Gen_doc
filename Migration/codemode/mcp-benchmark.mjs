// Fixed replay, no provider and no permission to commit. Tool calls use real
// rmcp stdio and @opencode/codemode. Tokenization runs outside measured spans.
import assert from "node:assert/strict"
import { spawn, spawnSync } from "node:child_process"
import { createHash } from "node:crypto"
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"
import { createInterface } from "node:readline"
import { once } from "node:events"
import { CodeMode, Tool } from "@opencode/codemode"
import { Effect, Schema } from "effect"
import { withEditor } from "../mcp/host/editor.mjs"
import { getEncoding } from "js-tiktoken"

const [cli, server] = process.argv.slice(2, 4).map(p => resolve(p))
const parity = process.argv[4] === "--parity" ? resolve(process.argv[5]) : null
const pairs = parity ? 0 : Number(process.argv[4] ?? 5)
assert(cli && server && (parity || (Number.isInteger(pairs) && pairs > 0 && pairs <= 100)),
  "node mcp-benchmark.mjs <rdgen-probe> <GenDoc_CLI> [cold/warm pairs]")
const work = mkdtempSync(join(tmpdir(), "rdgen-benchmark-"))
const enc = parity ? null : getEncoding("o200k_base")
const json = JSON.stringify
const hash = data => createHash("sha256").update(data).digest("hex")
const bytes = text => Buffer.byteLength(text, "utf8")
const emit = row => console.log(json(row))
const ms = n => Math.round(n * 1000) / 1000
const pct = (values, q) => values.toSorted((a,b) => a - b)[Math.ceil(values.length * q) - 1]
const distribution = values => ({ n:values.length, p50:pct(values, .50), p95:pct(values, .95) })
const tokens = text => enc.encode(text).length
const document = "ST-001"
const file = "docs/ST-001.md"
const replacement = "Сверить состав комплекта с ведомостью и указать дату проверки."
const changes = [{id:"s4.1", value:replacement}]
const mime = "text/html;profile=mcp-app"
const uri = "ui://rdgen/editor"
const options = {cwd:work, windowsHide:true, timeout:120000}
const sourcePath = join(work, file)
const review = ["4","4.1","5","6","7","8","7","6","5","4.1"]
const largeReview = [2,11,50,101,250,500,1000,2500,4000,5000].map(n => "4." + n)
const inspect = section => "GenDoc_CLI --cli inspect --input " + file + " --select missing --node s" + section + " --json"
const allowed = new Set([...review,...largeReview].map(inspect))
const runArgs = ["run","--request","-","--json","--dry-run"]
const initialJob = JSON.parse(readFileSync(new URL("../fixtures/release.json", import.meta.url), "utf8"))

function control(args, input) {
  const r = spawnSync(cli,args,{...options,encoding:"utf8",input:input && json(input)})
  assert.ifError(r.error)
  assert.equal(r.status,0,"control CLI failed")
  return JSON.parse(r.stdout)
}

// Use real CLI output for the base document. Add only siblings of section 4.1.
// CLI parsing, the reference dry run and reviewing 4.5000 validate this fixture.
function fixture(base, large) {
  const extra = large ? Array.from({length:4999}, (_,i) =>
    `## 4.${i+2} Проверка ${i+2}\n\nСверить запись № ${i+2} с ведомостью.\n\n`).join("") : ""
  const md = base.replace("## 5 Технические требования", extra + "## 5 Технические требования")
  const sections = large ? largeReview : review
  const subsections = md.match(/^## 4\.\d+ /gm)?.length
  assert.equal(subsections,large ? 5000 : 1)
  writeFileSync(sourcePath,md)
  const info = control(inspect("4.1").split(" ").slice(2))
  assert.equal(info.node.id,"s4.1")
  const job = {
    v:1, request_id:"benchmark", source:{file,if_match:info.etag},
    ops:[{op:"edit",id:"s4.1",value:{body:replacement}}], output:{mode:"update",formats:["md"]},
  }
  const expected = control(runArgs,job)
  assert.equal(expected.state,"dry_run")
  return { sections, subsections, sourceBytes:bytes(md), sourceSha256:hash(md),
    expectedMdSha256:expected.files.md.sha256, job }
}

// Never infer a missing RSS sample from the harness RSS. Linux exposes
// VmHWM for each live Rust child. The CLI may exit before the first sample.
function meter(child) {
  let peak = null
  const sample = () => {
    if (process.platform !== "linux") return
    try {
      const match = readFileSync(`/proc/${child.pid}/status`, "utf8").match(/^VmHWM:\s+(\d+) kB/m)
      if (match) peak = Math.max(peak ?? 0,Number(match[1]))
    } catch (e) {
      if (!["ESRCH","ENOENT"].includes(e.code)) throw e
    }
  }
  const timer = process.platform === "linux" && setInterval(sample,4)
  child.once("close",() => clearInterval(timer))
  return () => { sample(); return peak }
}
function rust(child) {
  const peak = meter(child)
  let error
  child.once("error",e => {error=e})
  child.stderr.resume()
  return () => { if (error) throw error; return peak() }
}

function trial() {
  const t = { wire:[], model:[], timings:[], cli:[], rustPeaks:[], execute:0 }
  t.modelTool = (name,args,reply) => {
    t.model.push({output:json({name,arguments:args}),input:json(reply)})
  }
  t.time = async (name, fn) => {
    const start = performance.now()
    const result = await fn()
    t.timings.push({name,ms:ms(performance.now()-start)})
    return result
  }
  return t
}

function mcp(apps) {
  const child = spawn(server,["--workspace",work],{cwd:work,windowsHide:true})
  const peak = rust(child)
  const lines = createInterface({input:child.stdout,crlfDelay:Infinity})[Symbol.asyncIterator]()
  let id = 0, schemas, resourceBytes = 0, protocol
  const send = async (t,method,params,channel="setup") => {
    const notification = method.startsWith("notifications/")
    const packet = json({jsonrpc:"2.0", ...(notification ? {} : {id:++id}), method, params})+"\n"
    child.stdin.write(packet)
    const record = {channel,method:params.name || method,tx:bytes(packet),rx:0}
    t.wire.push(record)
    if (notification) return
    const timeout = setTimeout(()=>child.kill(),120000)
    try {
      const {value,done} = await lines.next()
      assert(!done,"MCP server exited before replying")
      const reply = JSON.parse(value)
      record.rx = bytes(value)+1
      assert.equal(reply.id,id)
      assert(!reply.error,method+" failed")
      assert(!reply.result.isError,record.method+" returned isError")
      t.rustPeaks.push(peak())
      return reply.result
    } finally { clearTimeout(timeout) }
  }
  return {
    async setup(t) {
      const capabilities = apps ? {extensions:{"io.modelcontextprotocol/ui":{mimeTypes:[mime]}}} : {}
      const info = await send(t,"initialize",{
        protocolVersion:"2025-11-25",capabilities,clientInfo:{name:"rdgen-benchmark",version:"1"},
      })
      protocol = info.protocolVersion
      await send(t,"notifications/initialized",{})
      schemas = (await send(t,"tools/list",{})).tools
      const resources = (await send(t,"resources/list",{})).resources
      assert.equal(resources.some(r=>r.uri===uri),apps)
      assert.equal(schemas.some(s=>s.name==="rdgen_view"),apps)
      if (apps) {
        const [resource] = (await send(t,"resources/read",{uri},"resource")).contents
        assert.equal(resource.mimeType,mime)
        resourceBytes = bytes(resource.text)
      }
    },
    schema() {
      const model = schemas.filter(s=>!s._meta?.ui?.visibility || s._meta.ui.visibility.includes("model"))
      assert(!model.some(s=>s.name==="rdgen_view"))
      return { protocol, resourceBytes, all:schemas, model:model.map(({name,description,inputSchema})=>({name,description,inputSchema})) }
    },
    async call(t,name,args) {
      const definition = schemas.find(s=>s.name===name)
      assert(definition,name+" unavailable")
      const ui = definition._meta?.ui?.visibility?.join(",")==="app"
      const result = await t.time(name,()=>send(t,"tools/call",{name,arguments:args},ui?"ui":"model"))
      if (ui) return result.structuredContent
      // Count structuredContent if ever returned to a model-visible tool.
      const {content,structuredContent} = result
      t.modelTool(name,args,{content,structuredContent})
      return JSON.parse(content[0].text)
    },
    async close() {
      if (child.exitCode!==null || child.signalCode!==null) return
      const done = once(child,"close")
      child.stdin.end()
      const timer = setTimeout(()=>child.kill(),3000)
      try { await done } finally { clearTimeout(timer) }
    }
  }
}

function codeMode(f) {
  let active, runtime
  async function cliCall(args,input) {
    const command = ["--cli",...args,"--workspace",work]
    const child = spawn(server,command,options)
    const peak = rust(child)
    let output = ""
    child.stdout.setEncoding("utf8")
    child.stdout.on("data",chunk => { output+=chunk; peak() })
    const done = once(child,"close")
    child.stdin.end(input)
    const [exitCode] = await done
    assert.equal(exitCode,0)
    active.rustPeaks.push(peak())
    active.cli.push({name:args[0],rx:bytes(output),tx:bytes(json(command))+bytes(input ?? "")})
    return {output,exitCode,truncated:false}
  }
  const output = Schema.Struct({output:Schema.String,exitCode:Schema.Number,truncated:Schema.Boolean})
  const shell = Tool.make({
    description:"Run an allowed GenDoc_CLI --cli command",
    input:Schema.Struct({command:Schema.String,timeout:Schema.optionalKey(Schema.Number)}),output,
    execute:({command})=>Effect.promise(()=>{
      assert(allowed.has(command))
      return cliCall(command.split(" ").slice(2))
    }),
  })
  const request = Tool.make({
    description:"Pass one dry-run JSON request to GenDoc_CLI --cli on stdin",
    input:Schema.Struct({action:Schema.String,content:Schema.String}),output,
    execute:({action,content})=>Effect.promise(()=>{
      assert.equal(action,"run")
      assert.deepEqual(JSON.parse(content),f.job)
      return cliCall(runArgs,content)
    }),
  })
  return {
    setup() { runtime=CodeMode.make({tools:{shell,request},limits:{timeoutMs:120000,maxToolCalls:3}}) },
    schema() {
      const tool = {name:"execute", description:json(runtime.catalog),
        inputSchema:{type:"object",properties:{code:{type:"string"}},required:["code"]}}
      return {protocol:"@opencode/codemode", resourceBytes:0, all:[tool], model:[tool]}
    },
    async execute(t,code) {
      active=t
      t.execute++
      const result = await t.time("execute",()=>Effect.runPromise(runtime.execute(code)))
      assert(result.ok && !result.truncated,"Code Mode failed")
      t.modelTool("execute",{code},result.value)
      return result.value
    },
    close(){}
  }
}

function program(section,edit) {
  const read = `const d=JSON.parse((await tools.shell({command:${json(inspect(section))}})).output)`
  if (!edit) return read+"\nreturn {doc_id:d.doc_id, revision:d.revision, missing:d.missing, node:d.node}"
  return read+`
const job={v:1,request_id:"benchmark",source:{file:"docs/ST-001.md",if_match:d.etag},
  ops:[{op:"edit",id:"s4.1",value:{body:${json(replacement)}}}],output:{mode:"update",formats:["md"]}}
const r=JSON.parse((await tools.request({action:"run",content:JSON.stringify(job)})).output)
return {md_sha256:r.files.md.sha256}`
}

async function scenario(client,mode,task,t,f) {
  const initial = {document,section:"4.1"}
  const apps = mode==="apps", code = mode==="code"
  const edit = task==="edit"
  const user = [edit ? `Замени текст раздела 4.1 стандарта ST-001 на «${replacement}». Покажи результат до записи.`
                     : "Открой раздел 4.1 стандарта ST-001."]
  const open = !code && (apps || edit) ? await client.call(t,"rdgen_open",initial) : null
  const session = open?.session
  const read = async section => {
    const data = code ? await client.execute(t,program(section,false))
      : apps ? await client.call(t,"rdgen_view",{session,section})
             : await client.call(t,"rdgen_inspect",{document,section})
    assert.equal(data.node.id,"s"+section)
    return hash(json([data.node.id,data.node.title,data.node.body]))
  }
  if (edit) {
    const result = code ? await client.execute(t,program("4.1",true))
                        : await client.call(t,"rdgen_propose",{session,changes})
    if (!code) assert.equal(result.proposed,changes.length)
    assert.equal(result.md_sha256,f.expectedMdSha256)
    if (apps) {
      const view = await client.call(t,"rdgen_view",{session,section:"4.1"})
      assert.deepEqual(view.proposals,changes)
      const preview = await client.call(t,"rdgen_preview",{session,mode:"save",changes:view.proposals})
      assert.equal(preview.files.md.sha256,f.expectedMdSha256)
    }
    return {user,checksum:result.md_sha256,transitions:0,additional:0}
  }
  const visited = [await read("4.1")]
  const base=t.model.length
  for (const section of f.sections) {
    if (!apps) user.push("Открой раздел "+section+".")
    visited.push(await read(section))
  }
  const additional=t.model.length-base
  assert.equal(additional,apps?0:10)
  return {user,checksum:hash(json(visited)),transitions:10,additional}
}

function record(t,schema,result,f,identity) {
  const {all,model,resourceBytes,protocol}=schema
  const responses=t.model.map(e=>e.input)
  const args=t.model.map(e=>e.output)
  // Two witnesses in separate parts of our fixture. Neither may occur in
  // any projection, including the serialized Code Mode program or schemas.
  const projected=[...responses,...args,...result.user,json(model)]
  const sentFullDocument=projected.some(s=>["Комплекты проектной документации.","Лист регистрации изменений"].some(x=>s.includes(x)))
  assert(!sentFullDocument,"Unexpected document contents in model projection")
  const visibleSchemaTokens=tokens(json(model))
  const sumTokens = values => values.reduce((n,v)=>n+tokens(v),0)
  const responseTokens=sumTokens(responses)
  const promptTokens=sumTokens(result.user)
  const sum = (rows,key)=>rows.reduce((n,v)=>n+v[key],0)
  const rustPeaks=t.rustPeaks.filter(Number.isFinite)
  const hidden=t.wire.filter(v=>v.channel==="ui")
  const row = {
    type:"trial",...identity,protocol,sourceBytes:f.sourceBytes,sourceSha256:f.sourceSha256,
    outputSha256:result.checksum,transitions:result.transitions,
    providerCalls:0,providerUsage:null,modelToolSteps:t.model.length,additionalModelSteps:result.additional,
    visibleSchemaBytes:bytes(json(model)),visibleSchemaTokens,allSchemaTokens:tokens(json(all)),
    promptTokens,responseTokens,estimatedInputTokens:visibleSchemaTokens+promptTokens+responseTokens,
    estimatedOutputTokens:sumTokens(args),sentFullDocument,
    setupMs:t.setupMs,actionMs:ms(sum(t.timings,"ms")),totalMs:ms(t.setupMs+sum(t.timings,"ms")),
    mcpTxBytes:sum(t.wire,"tx"),mcpRxBytes:sum(t.wire,"rx"),
    modelMcpRxBytes:sum(t.wire.filter(v=>v.channel==="model"),"rx"),
    uiTxBytes:sum(hidden,"tx"),uiRxBytes:sum(hidden,"rx"),
    uiHtmlBytes:identity.phase==="cold"?resourceBytes:0,uiCalls:hidden.length,
    execute:t.execute,nested:t.cli.length,cliRxBytes:sum(t.cli,"rx"),cliTxBytes:sum(t.cli,"tx"),
    rustPeakKiB:rustPeaks.length?Math.max(...rustPeaks):null,rustSamples:rustPeaks.length,
    harnessRssKiB:Math.round(process.memoryUsage.rss()/1024),
    timings:t.timings,wire:t.wire,cli:t.cli,
  }
  emit(row)
  return row
}

function summarize(rows) {
  const metrics = ["totalMs","setupMs","actionMs","estimatedInputTokens","estimatedOutputTokens",
    "visibleSchemaTokens","mcpRxBytes","uiRxBytes","uiHtmlBytes","modelMcpRxBytes",
    "cliRxBytes","rustPeakKiB","desktopPeakKiB","harnessRssKiB","modelToolSteps","additionalModelSteps"]
  const groups = Map.groupBy(rows,r=>json([r.task,r.subsections,r.mode,r.phase]))
  for(const [key,items] of groups) {
    const [task,subsections,mode,phase]=JSON.parse(key)
    const stats={}
    for(const metric of metrics) {
      const values=items.map(r=>r[metric]).filter(Number.isFinite)
      stats[metric]=values.length?distribution(values):null
    }
    if(task==="review") stats.transitionMs=distribution(items.flatMap(r=>r.timings.slice(-10).map(a=>a.ms)))
    emit({type:"summary",task,subsections,mode,phase,...stats})
  }
}

async function checkAcceptance(dir) {
  const reference = JSON.parse(readFileSync(join(dir,"report.json"),"utf8"))
  const kinds = ["Code","Policy","BP","ST","PM","WM","Basis"]
  assert.equal(reference.length,kinds.length)
  const client=mcp(true), t=trial()
  try {
    await client.setup(t)
    for (const kind of kinds) {
      const id=kind+"-001"
      const item=reference.find(r=>r.type===kind)
      assert.equal(item.doc_id,id)
      const input=join(work,"docs",id+".md")
      const original=readFileSync(join(dir,kind,"gui",id+".md"))
      writeFileSync(input,original)
      const {session}=await client.call(t,"rdgen_open",{document:id,section:"4.1"})
      const view=await client.call(t,"rdgen_view",{session,section:"4.1"})
      assert.equal(view.type,kind)
      assert.equal(view.node.id,"s4.1")
      assert.deepEqual(view.missing,[])
      const dry=await client.call(t,"rdgen_preview",{session,changes:[],mode:"release"})
      assert.equal(dry.state,"dry_run")
      assert.equal(hash(readFileSync(input)),hash(original))
      const report={type:"parity",kind,mode:dry.state}
      for (const ext of ["md","docx"]) {
        const name=id+"."+ext
        const gui=hash(readFileSync(join(dir,kind,"gui",name)))
        const cli=hash(readFileSync(join(dir,kind,"cli",name)))
        const prepared=dry.files[ext].sha256
        assert.equal(gui,item[ext].gui_sha256)
        assert.equal(cli,item[ext].cli_sha256)
        assert.equal(prepared,gui)
        assert.equal(prepared,cli)
        report[ext]={gui,cli,prepared}
      }
      emit(report)
    }
  } finally { await client.close() }
}

async function benchmark(editor, executable) {
  const desktopPeak = meter(editor)
  emit({type:"environment", pairs, node:process.version,platform:process.platform,arch:process.arch,
    tokenizer:"o200k_base", provider:null, probeSha256:hash(readFileSync(cli)),serverSha256:hash(readFileSync(server)),
    desktopSha256:hash(readFileSync(executable)),
    lockSha256:hash(readFileSync(new URL("./package-lock.json",import.meta.url)))})
  const baseFile=control(["run","--request","-","--json"],initialJob).files.md.path
  const base=readFileSync(join(work,baseFile),"utf8")
  const rows=[]
  for(const large of [false,true]) {
    const f=fixture(base,large)
    for(const task of ["edit","review"]) {
      let expected
      for(let pair=1;pair<=pairs;pair++) {
        const modes=["plain","code","apps"]
        for(let i=0;i<3;i++) {
          const mode=modes[(i+pair-1)%3]
          let client
          try {
            for(const phase of ["cold","warm"]) {
              const t=trial()
              t.setupMs=0
              if(phase==="cold"){
                const start=performance.now()
                client=mode==="code"?codeMode(f):mcp(mode==="apps")
                await client.setup(t)
                t.setupMs=ms(performance.now()-start)
              }
              const result=await scenario(client,mode,task,t,f)
              expected ??= result.checksum
              assert.equal(result.checksum,expected,"Different review or output across modes")
              assert.equal(hash(readFileSync(sourcePath)),f.sourceSha256,"Source changed")
              rows.push(record(t,client.schema(),result,f,{task,subsections:f.subsections,pair,mode,phase,desktopPeakKiB:desktopPeak()}))
            }
          } finally { await client?.close() }
        }
      }
    }
  }
  summarize(rows)
}

try {
  await withEditor(server, work, parity ? () => checkAcceptance(parity) : benchmark)
} finally { rmSync(work,{recursive:true,force:true}) }
