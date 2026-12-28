// Bundle once at development time. Cargo embeds the exact reviewed HTML bytes.
import { readFileSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { build, transform } from 'esbuild';

const read = file => readFileSync(file, 'utf8').replaceAll('\r\n', '\n');
const digest = value => "'sha256-" + createHash('sha256').update(value).digest('base64') + "'";
const js = (await build({
  entryPoints: ['editor.ts'], bundle: true, minify: true, write: false,
  // Strip SDK PostMessageTransport logging. RPC payloads contain the user's text.
  drop: ['console'], format: 'iife', charset: 'utf8', target: 'es2022', legalComments: 'inline'
})).outputFiles[0].text;
const css = (await transform(read('styles.css'), { loader: 'css', minify: true })).code;
const csp = "default-src 'none'; base-uri 'none'; form-action 'none'; script-src " +
  digest(js) + '; style-src ' + digest(css);
const licenses = ['@modelcontextprotocol/ext-apps', '@modelcontextprotocol/client',
  '@modelcontextprotocol/core', 'zod'].map(name => name + '\n' + read('node_modules/' + name + '/LICENSE'));
const html = read('shell.html')
  .replace('<!--platform-->', () => '<meta http-equiv="Content-Security-Policy" content="' + csp + '">\n<style>' + css + '</style>')
  .replace('<!--bundle-->', () => '<script>' + js + '</script>');
writeFileSync('editor.html', html + '<!-- Bundled dependencies\n' +
  licenses.join('\n').replaceAll('--', '−−') + '\n-->\n');
