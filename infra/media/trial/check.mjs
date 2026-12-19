// Checks the trial page, and so the design's key settings, against a LiveKit
// server on this machine, with Chromium's fake camera and microphone:
//   - two participants with keys decode each other's video;
//   - one without keys, in the same room, decodes nothing;
//   - switching keys mid-call keeps the video coming, with no reconnecting,
//     and really changes the key: one holding only the first key stops.
// It starts livekit-server with livekit.yaml.in (TURN off, loopback on) and
// makes tokens with token.py, so both are checked too.
//
//   LIVEKIT_SERVER=/path/to/livekit-server node infra/media/trial/check.mjs
//
// Needs Node, Playwright with Chromium, Python 3, and livekit-server at the
// version docker-compose.yml pins. SDK_DIR serves a local copy of
// livekit-client's dist/ folder instead of the CDN.
import { execFileSync, spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, extname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const { chromium } = createRequire(import.meta.url)('playwright');
const here = dirname(fileURLToPath(import.meta.url));
const media = join(here, '..');
const sdkDir = process.env.SDK_DIR;
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

// LiveKit's settings as deployed, changed only to run here: TURN needs a
// certificate, and the browser reaches the server over loopback.
const template = readFileSync(join(media, 'livekit.yaml.in'), 'utf8');
const config = template
  .replaceAll('${TURN_DOMAIN}', 'localhost')
  .replace('turn:\n  enabled: true', 'turn:\n  enabled: false')
  .replace('  use_external_ip: true', '  use_external_ip: false\n  node_ip: 127.0.0.1\n  enable_loopback_candidate: true');
if (!config.includes('enabled: false') || !config.includes('node_ip: 127.0.0.1')) {
  throw new Error('livekit.yaml.in changed shape; update check.mjs');
}
const dir = mkdtempSync(join(tmpdir(), 'call-trial-'));
writeFileSync(join(dir, 'livekit.yaml'), config);

const key = 'APIcheck';
const secret = randomBytes(24).toString('hex');
let log = '';
const livekit = spawn(process.env.LIVEKIT_SERVER ?? 'livekit-server', ['--config', join(dir, 'livekit.yaml')], {
  env: { ...process.env, LIVEKIT_KEYS: `${key}: ${secret}` },
  stdio: ['ignore', 'pipe', 'pipe'],
});
livekit.stdout.on('data', (d) => { log += d; });
livekit.stderr.on('data', (d) => { log += d; });

// The page, and the local SDK copy if there is one.
const types = { '.html': 'text/html', '.mjs': 'text/javascript', '.js': 'text/javascript' };
const site = createServer((req, res) => {
  const path = new URL(req.url, 'http://localhost').pathname;
  let file = null;
  if (path === '/') file = join(here, 'index.html');
  else if (sdkDir && path.startsWith('/sdk/') && !path.includes('..')) file = join(sdkDir, path.slice(5));
  if (!file || !existsSync(file)) {
    res.writeHead(404).end();
    return;
  }
  res.writeHead(200, { 'content-type': types[extname(file)] ?? 'application/octet-stream' }).end(readFileSync(file));
});
await new Promise((resolve) => site.listen(8000, '127.0.0.1', resolve));

const failures = [];
const check = (ok, what) => {
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`);
  if (!ok) failures.push(what);
};

let browser;
try {
  let up = false;
  for (let i = 0; i < 40 && !up; i++) {
    up = await fetch('http://127.0.0.1:7880').then((r) => r.ok, () => false);
    if (!up) await sleep(250);
  }
  check(up, 'LiveKit starts with livekit.yaml.in');
  if (!up) throw new Error('LiveKit did not start');

  const token = (identity) => execFileSync(
    'python3',
    [join(media, 'token.py'), '--room', 'check', '--identity', identity, '--hours', '1', '--env', '/dev/null'],
    { env: { ...process.env, LIVEKIT_API_KEY: key, LIVEKIT_API_SECRET: secret } },
  ).toString().trim();

  browser = await chromium.launch({
    args: ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream', '--autoplay-policy=no-user-gesture-required'],
  });
  const open = async (identity, mode) => {
    const page = await (await browser.newContext()).newPage();
    page.on('pageerror', (e) => console.log(`[${identity}] ${e.message}`));
    const query = new URLSearchParams({ url: 'ws://127.0.0.1:7880', token: token(identity), secret: 'check', mode });
    if (sdkDir) query.set('sdk', 'local');
    await page.goto(`http://127.0.0.1:8000/?${query}`);
    await page.waitForFunction(() => window.trial, null, { timeout: 30000 });
    await page.evaluate(() => window.trial.join());
    return page;
  };
  const state = (page) => page.evaluate(() => window.trial.state());
  const decoded = async (page, from) => (await state(page)).remotes.find((r) => r.identity === from)?.framesDecoded ?? 0;

  const alice = await open('alice', 'keys');
  const bob = await open('bob', 'keys');
  const eve = await open('eve', 'none');
  const carol = await open('carol', 'first');
  await sleep(10000);

  const a = await state(alice);
  check(a.connected && a.e2ee, 'alice is connected with encryption on');
  check(await decoded(alice, 'bob') > 30, `alice decodes bob (${await decoded(alice, 'bob')} frames)`);
  check(await decoded(bob, 'alice') > 30, `bob decodes alice (${await decoded(bob, 'alice')} frames)`);
  const eveSaw = (await state(eve)).remotes;
  check(eveSaw.length === 3, `eve, without keys, is in the room with the others (${eveSaw.map((r) => r.identity).join(', ')})`);
  check(eveSaw.every((r) => r.framesDecoded === 0), `eve decodes nothing (${eveSaw.map((r) => `${r.identity}: ${r.framesDecoded}`).join(', ')})`);

  check(await decoded(carol, 'alice') > 30, `carol, with only the first keys, decodes alice before any switch (${await decoded(carol, 'alice')} frames)`);
  const before = await decoded(bob, 'alice');
  await alice.evaluate(() => window.trial.nextKey());
  await sleep(1000);
  await alice.evaluate(() => window.trial.nextKey());
  await sleep(5000);
  const after = await decoded(bob, 'alice');
  const carolBefore = await decoded(carol, 'alice');
  await sleep(3000);
  const carolAfter = await decoded(carol, 'alice');
  check(carolAfter - carolBefore === 0, `carol stops decoding alice after the switch (${carolAfter - carolBefore} frames in 3 s)`);
  check(await decoded(carol, 'bob') > 30, `carol still decodes bob, who didn't switch (${await decoded(carol, 'bob')} frames)`);
  check((await state(alice)).sendingIndex === 2, 'alice now sends with key 2');
  check(after - before > 60, `bob keeps decoding alice across two key switches (${after - before} frames in 6 s)`);
  check((await state(bob)).connected, 'bob never had to reconnect');
} catch (e) {
  failures.push(e.message);
  console.log(`FAIL ${e.message}`);
} finally {
  await browser?.close();
  site.close();
  livekit.kill();
}

if (failures.length) {
  console.log(`\n${failures.length} failed. LiveKit's log ends:\n${log.split('\n').slice(-30).join('\n')}`);
  process.exit(1);
}
console.log('\nAll checks passed.');
