// Run a local MCP client against a disposable profile, without an LLM or keys.
import { spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { cp, mkdtemp, rm } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline/promises';

const binary = resolve(process.argv[2] ?? 'target/debug/hitr');
const check = spawnSync(binary, ['--version'], { encoding: 'utf8', timeout: 5000 });
const version = check.stdout?.match(/^hitr (\d+)\.(\d+)\./);
if (!version || (Number(version[1]) === 0 && Number(version[2]) < 4)) {
  console.error('This demo needs Hitr 0.4.0 or later. Check the executable path or build from source.');
  process.exit(1);
}
const profile = await mkdtemp('/tmp/hitr-demo-');
const env = { ...process.env, HITR_DATA_DIR: profile };
const prompt = createInterface({ input: process.stdin, output: process.stdout });
let desktop;
let bridge;
try {
  await cp(new URL('./playground/', import.meta.url), join(profile, 'collections/default'), { recursive: true });
  desktop = spawn(binary, [], { env, stdio: ['ignore', 'inherit', 'inherit'] });
  await once(desktop, 'spawn');
  console.log('In the new floating Hitr icon, choose Open APIs. Unlock with a disposable password.');
  console.log('Enable MCP. For Playground choose Set access → Approval required → In 5 minutes → Grant access.');
  await prompt.question('Press Enter to read a JSONPlaceholder post and request a simulated write. ');
  if (desktop.exitCode !== null || desktop.signalCode) throw new Error('The demo app closed.');

  bridge = spawn(binary, ['mcp'], { env, stdio: ['pipe', 'pipe', 'inherit'] });
  await once(bridge, 'spawn');
  const lines = createInterface({ input: bridge.stdout })[Symbol.asyncIterator]();
  let id = 0;
  function send(message) {
    bridge.stdin.write(JSON.stringify({ jsonrpc: '2.0', ...message }) + '\n');
  }
  async function call(method, params) {
    send({ id: ++id, method, params });
    while (true) {
      const line = await lines.next();
      if (line.done) throw new Error('Hitr disconnected. Check that MCP is enabled.');
      const reply = JSON.parse(line.value);
      if (reply.id !== id) continue;
      if (reply.error) throw new Error(reply.error.message);
      if (reply.result.isError) throw new Error(reply.result.content[0].text);
      return reply.result.structuredContent ?? reply.result;
    }
  }
  await call('initialize', {
    protocolVersion: '2025-11-25', capabilities: {}, clientInfo: { name: 'hitr-demo', version: '1' },
  });
  send({ method: 'notifications/initialized' });
  const tools = (name, args) => call('tools/call', { name, arguments: args });
  const { environments, requests } = await tools('search_requests', { query: '' });
  if (!environments.includes('Playground') || !['read.yml', 'create.yml'].every(
    id => requests.some(r => r.request_id === id)
  )) throw new Error('Check the Playground collection and temporary grant.');
  const run = request_id => tools('send_request', { environment: 'Playground', request_id });
  console.log('Review the GET in Hitr. Choose Allow once to continue to the POST.');
  console.log('GET /posts/1 →', (await run('read.yml')).status);
  console.log('Review the POST in Hitr. Choose Allow once or Deny.');
  console.log('POST /posts →', (await run('create.yml')).status);
} catch (error) {
  console.error(error.message);
  if (!error.message.startsWith('Request denied in Hitr.')) process.exitCode = 1;
} finally {
  prompt.close();
  bridge?.kill();
  if (desktop?.pid && desktop.exitCode === null && !desktop.signalCode) {
    console.log('Quit the demo app with ⌘Q to remove its temporary profile.');
    await once(desktop, 'exit');
  }
  await rm(profile, { recursive: true, force: true });
}
