// Use only a disposable workspace. The editor owns the data and the MCP client
// only connects. Neither startup nor its readiness probe is a benchmark sample.
import assert from "node:assert/strict"
import { spawn, spawnSync } from "node:child_process"
import { once } from "node:events"
import { dirname, extname, join } from "node:path"
import { setTimeout as sleep } from "node:timers/promises"

export async function withEditor(server, workspace, run) {
  const executable = join(dirname(server), "rdgen-desktop" + extname(server))
  const options = {cwd:workspace, windowsHide:true}
  function ready() {
    const probe = spawnSync(server, ["--cli","schema","--workspace",workspace,"--json"],
      {...options, encoding:"utf8", timeout:10000})
    assert.ifError(probe.error)
    if (probe.status === 6 && (probe.stderr + probe.stdout).includes("APP_NOT_RUNNING")) return false
    assert.equal(probe.status, 0, probe.stderr || probe.stdout)
    const schema = JSON.parse(probe.stdout)
    assert(schema.ok && schema.types.includes("ST"))
    return true
  }
  assert(!ready(), "Use a fresh workspace without a running editor")
  const editor = spawn(executable, ["--workspace",workspace], {...options, stdio:["ignore","ignore","inherit"]})
  await once(editor, "spawn")
  try {
    const deadline = Date.now() + 45000
    while (!ready()) {
      assert(editor.exitCode === null && editor.signalCode === null, "Editor exited at startup")
      assert(Date.now() < deadline, "Editor did not become ready")
      await sleep(150)
    }
    const result = await run(editor, executable)
    assert(editor.exitCode === null && editor.signalCode === null, "Editor exited during the test")
    return result
  } finally {
    if (editor.exitCode === null && editor.signalCode === null) {
      const stopped = once(editor, "exit")
      editor.kill()
      const timer = setTimeout(() => editor.kill("SIGKILL"), 3000)
      try { await stopped } finally { clearTimeout(timer) }
    }
  }
}
