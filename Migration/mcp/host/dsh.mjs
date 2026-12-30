// Isolated Cordis services identical to the MCP package's host.spec.ts.
// Run in a disposable npm project, without reading or changing a DSH profile.
import assert from 'node:assert/strict'
import { realpathSync } from 'node:fs'
import { withEditor } from './editor.mjs'
import { Context } from '@deepseek-ai/cordis'
import PersistedSessionDataService from '@deepseek-ai/dsh-session-data-persisted'
import SessionProjectionRegistry from '@deepseek-ai/dsh-session-projection'
import SystemPrompt from '@deepseek-ai/dsh-system-prompt'
import Tools from '@deepseek-ai/dsh-tools'
import { NativeToolRegistry } from '@deepseek-ai/dsh-tools/pipeline'
import { McpClientHost } from '@deepseek-ai/dsh-mcp-client'

const [command, ...args] = process.argv.slice(2)
assert(command && args.length === 2 && args[0] === '--workspace', 'node dsh.mjs <GenDoc_CLI> --workspace <demo>')
const server = realpathSync(command)
args[1] = realpathSync(args[1])
await withEditor(server, args[1], exercise)

async function exercise() {
  const ctx = new Context()
  try {
    await ctx.plugin(PersistedSessionDataService)
    await ctx.plugin(SessionProjectionRegistry)
    await ctx.plugin(SystemPrompt)
    await ctx.plugin(Tools)
    ctx.tools.setRoot(new NativeToolRegistry())
    await ctx.plugin(McpClientHost)
    const host = ctx.get('mcpClientHost')
    const config = host.validate({ transport: 'stdio', serverName: 'demo', command: server, args }, ['demo'])
    const probe = await host.probe(config)
    assert.equal(probe.ok, true)
    assert(probe.toolNames.includes('rdgen_open') && !probe.toolNames.includes('rdgen_view'))
    const instance = host.mount(config)
    try {
      const status = (await instance.ready).current()
      assert.equal(status.state, 'connected')
      assert(!ctx.tools.get('mcp__demo__rdgen_view'))
      const open = ctx.tools.get('mcp__demo__rdgen_open')
      const request = { document:'ST-001', section:'4.1' }
      const result = await open.execute(request, { signal: AbortSignal.timeout(10000) })
      const text = result.content[0].text
      assert.equal(JSON.parse(text).document, 'ST-001')
      assert(!/<!doctype|ui:\/\/|Сверить состав комплекта/i.test(text))
      console.log(JSON.stringify({ probe, state: status.state, bytes: Buffer.byteLength(text), tool:open.name }))
    } finally { await instance.dispose() }
  } finally { await ctx.fiber.dispose() }
}
