// The app inside the real Q2 Pod firmware, in q2-emulation's core (https://github.com/lampsonlnguyen/q2-emulation):
// opened from Library > Games, a game played with random input, options, sound, and the way out.
//   node tools/firmware-test.mjs Q2-EMULATION update.tar dist/.ipg-emu GAME.ipg [SECONDS [SEED [SHOTS]]]
// Fails on a crash, on no picture, or when the app can't be opened or left. The published core gives an app 160 MB of
// addresses (a Q2 gives 2 GB), too few for the recompiler, so there the game runs interpreted; the log line says which.
import fs from 'node:fs'; import path from 'node:path'; import assert from 'node:assert/strict'; import {pathToFileURL} from 'node:url';
const [emu, tar, app, game, seconds = '30', seed = '7', shots] = process.argv.slice(2);
const at = f => pathToFileURL(path.resolve(emu, 'web/runtime', f)).href;
const {Q2Core} = await import(at('core.js')); const {keyEvents, wheelReports, touchEvents} = await import(at('hardware.js'));
const card = [], add = (dir, to) => { for (const e of fs.readdirSync(dir, {withFileTypes: true})) e.isDirectory() ? add(path.join(dir, e.name), to + e.name + '/') : card.push({name: to + e.name, bytes: fs.readFileSync(path.join(dir, e.name)), mtime: 1.79e12}); };
add(app, '.ipg-emu/'); card.push({name: '.emuhub/ROMs/ipod/' + path.basename(game), bytes: fs.readFileSync(game), mtime: 1.79e12});
const data = fs.readFileSync(tar); let drawn = 0, ended = false, last = null, position = 100;
const q = await Q2Core.create(fs.readFileSync(path.join(emu, 'web/runtime/q2core.wasm')), {log() {}, audio() {}, event(kind) { if (kind === 2) drawn = 1; if (kind === 1) ended = true; }});
q.boot(data.subarray(data.indexOf('hsqs', 0, 'latin1')), card, [], {audio: true});
async function run(ms, until) { const end = performance.now() + ms; while (performance.now() < end) { const w = q.run(8), f = q.frame(); if (f) last = f.slice(); assert.ok(!ended, 'the firmware ended'); if (until?.()) return true; if (w > 0) await new Promise(r => setTimeout(r, Math.min(w, 5))); } return false; }
async function key(k, ms = 90, after = 300) { q.input(1, keyEvents(k, true)); await run(ms); q.input(1, keyEvents(k, false)); await run(after); }
async function wheel(n, after = 250) { const r = wheelReports(n, position); position = r.position; for (const e of r.reports) { q.input(3, e); await run(12); } await run(after); }
async function tap(x, y) { q.input(2, touchEvents(x, y, 'down')); await run(80); q.input(2, touchEvents(0, 0, 'up')); await run(300); }
function shot(name) { if (!shots || !last) return; fs.mkdirSync(shots, {recursive: true}); const p = Buffer.alloc(375 * 320 * 3); for (let i = 0; i < p.length / 3; i++) for (let c = 0; c < 3; c++) p[3 * i + c] = last[4 * i + c]; fs.writeFileSync(path.join(shots, name + '.ppm'), Buffer.concat([Buffer.from('P6\n375 320\n255\n'), p])); }
const running = () => { for (let i = 60; i < 6000; i++) { const b = q.read('/proc/' + i + '/cmdline'); if (b && Buffer.from(b).toString().includes('q2-ipg-emu')) return true; } return false; };
const log = () => { const b = q.read('/mnt/mmc/.emuhub/q2-ipg-emu/q2-ipg-emu.log'); return b ? Buffer.from(b).toString() : ''; };
const colours = () => { const s = new Set(), px = new Uint32Array(last.buffer.slice(last.byteOffset, last.byteOffset + 375 * 320 * 4)); for (const p of px) s.add(p); return s.size; };

assert.ok(await run(30000, () => drawn), 'the firmware drew nothing'); await run(6500);
await wheel(1); await key('centre', 90, 1500);                        // Skip the welcome
await key('centre', 90, 1000);                                        // Library
for (let i = 0; i < 3; i++) await wheel(4); await key('centre', 90, 1500); // Games
shot('1-games'); await key('centre', 90, 100); assert.ok(await run(15000, running), 'the app did not open from Library > Games');
await run(2500); shot('2-list'); assert.ok(colours() > 100, 'no cover flow');
await key('centre'); await run(20000, () => /^playing /m.test(log())); await run(4000); shot('3-game');
assert.match(log(), /^playing /m); assert.match(log(), /^sound: playing on /m, 'the firmware did not hand over the sound'); assert.ok(colours() > 20, 'no picture');
let x = Number(seed) | 0, acts = 0, opened = 0, most = 0; const rnd = n => { x ^= x << 13; x ^= x >>> 17; x ^= x << 5; return (x >>> 0) % n; };
for (const end = performance.now() + seconds * 1000; performance.now() < end; acts++) {
  if (!running()) { await run(1500); await key('centre', 90, 3500); assert.ok(running(), 'the app did not open again'); assert.doesNotMatch(log(), /did not end as it should/); opened++; }
  most = Math.max(most, q.stats().usedKb); const r = rnd(100);
  if (r < 40) await key('centre', 20 + rnd(150), 20 + rnd(500)); else if (r < 62) await wheel([-5, -2, -1, 1, 2, 5][rnd(6)], 30);
  else if (r < 80) await key(['next', 'prev', 'play'][rnd(3)], 20 + rnd(400), 50); else if (r < 84) await key('return', 60);
  else if (r < 92) await tap(188, 160); else if (r < 95) await tap(rnd(375), rnd(320)); else await run(rnd(2500));
  assert.doesNotMatch(log(), /^crashed|panicked|^game stopped/m);
}
shot('4-after'); if (!running()) { await run(1500); await key('centre', 90, 3500); }
q.input(1, keyEvents('return', true)); q.input(1, keyEvents('centre', true)); await run(1700); q.input(1, keyEvents('centre', false)); q.input(1, keyEvents('return', false));
assert.ok(await run(6000, () => !running()), 'Return and Centre did not leave the app'); await run(1500); shot('5-left');
const files = q.snapshot('/mnt/mmc').map(f => f.name); assert.ok(!files.includes('.emuhub/q2-ipg-emu/running'), 'it did not end as it should');
console.log(`${acts} random acts, opened again ${opened} times, most memory in all ${Math.round(most / 1024)} MB`); console.log(log()); process.exit(0);
