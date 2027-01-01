// The film's sound, made from nothing: a felt piano, a brush, a lock.
//   node site/score.mjs out.wav && ffmpeg -i out.wav -b:a 112k site/assets/film.mp3
// One beat is 0.8 seconds, and the film's cuts are on beats (`scenes` in
// assets/art.js): change both together.
import { writeFileSync } from 'node:fs';
const RATE = 44100, LONG = 32, N = RATE * LONG, TAU = Math.PI * 2;
const dry = [new Float32Array(N), new Float32Array(N)], wet = [new Float32Array(N), new Float32Array(N)];
let s = 5; const noise = () => ((s = Math.imul(s ^ (s >>> 15), 2246822519) + 0x9e3779b9 | 0) >>> 0) / 2147483648 - 1;
const hz = (name) => { const [, l, o] = name.match(/^([A-G]#?)(\d)$/); return 440 * 2 ** ((['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'].indexOf(l) + (o - 4) * 12 - 9) / 12); };
function put(at, long, pan, room, f) {
  const a = Math.round(at * RATE), l = Math.cos((pan + 1) * Math.PI / 4), r = Math.sin((pan + 1) * Math.PI / 4);
  for (let i = 0; i < long * RATE && a + i < N; i++) { const v = f(i / RATE); dry[0][a + i] += v * l; dry[1][a + i] += v * r; wet[0][a + i] += v * l * room; wet[1][a + i] += v * r * room; }
}
function piano(name, at, loud = .5, pan = 0) {
  const f = hz(name), dull = 1.5 + (1 - loud) * .9, hold = 2.6 * (220 / f) ** .35;
  put(at, 4, pan, .5, (t) => {
    let v = 0;
    for (let n = 1; n < 8; n++) { const p = f * n * Math.sqrt(1 + .0004 * n * n); if (p > 9000) break; v += (Math.sin(TAU * p * t) + .6 * Math.sin(TAU * p * 1.0011 * t + n)) / n ** dull * Math.exp(-t * (1 + n * .55) / hold); }
    return (v * .1 + noise() * .012 * Math.exp(-t * 90)) * loud * Math.min(1, t / .007);
  });
}
const bass = (name, at, long, loud = .5) => put(at, long + .4, 0, .1, (t) => (Math.sin(TAU * hz(name) * t) + .3 * Math.sin(TAU * 2 * hz(name) * t)) * .13 * loud * Math.min(1, t / .03) * Math.exp(-t * .7) * Math.min(1, (long + .4 - t) / .4));
const pad = (names, at, long, loud = .5) => names.forEach((n, k) => put(at, long, (k / (names.length - 1) - .5) * 1.4, .9, (t) => { const f = hz(n); return (Math.sin(TAU * f * t + Math.sin(t * 2.1 + k)) + .5 * Math.sin(TAU * f * 1.004 * t) + .18 * Math.sin(TAU * f * 2 * t)) * .022 * loud * Math.min(1, t / 1.3) * Math.min(1, (long - t) / 1.1); }));
const block = (at, f, loud, pan = 0) => put(at, .25, pan, .4, (t) => (Math.sin(TAU * f * t) * Math.exp(-t * 55) + .5 * Math.sin(TAU * f * 2.71 * t) * Math.exp(-t * 90) + noise() * .25 * Math.exp(-t * 300)) * .2 * loud);
const thud = (at, loud) => put(at, .6, 0, .2, (t) => Math.sin(TAU * (48 * t + 3.2 * (1 - Math.exp(-t * 22)))) * .42 * loud * Math.exp(-t * 9) * Math.min(1, t / .002));
function brush(at, long, loud, tone, shape, turn = () => 0) {
  let a = 0, b = 0; const from = Math.round(at * RATE);
  for (let i = 0; i < long * RATE && from + i < N; i++) {
    const k = i / (long * RATE), f = 2 * Math.sin(Math.PI * tone(k) / RATE), h = noise() - a - .7 * b; b += f * h; a += f * b;
    const v = b * loud * shape(k), p = (turn(k) + 1) * Math.PI / 4;
    for (const [c, g] of [[0, Math.cos(p)], [1, Math.sin(p)]]) { dry[c][from + i] += v * g; wet[c][from + i] += v * g * .25; }
  }
}
// Through the ring: air that rises into the cut.
const pass = (end) => { brush(end - 1.1, 1.3, .2, (k) => 250 + 3200 * k ** 2, (k) => k < .85 ? (k / .85) ** 2.2 : (1 - (k - .85) / .15) ** 2); };
const B = .8;
const arp = (at, notes, loud = .42) => notes.forEach((n, i) => n && piano(n, at + i * B / 2 + (i % 2) * .012, loud * (i % 4 === 0 ? 1.1 : .78 + (i % 3) * .07), Math.sin(i * 1.7) * .45));

// 1. The post office: the brush draws the Q, and its tail lands on a beat.
pad(['D3', 'A3', 'E4', 'F#4'], 0, 4.6, .9); pad(['G3', 'B3', 'D4', 'F#4'], 4, 3.6, .9);
bass('D2', 0, 3.8, .8); bass('G2', 4, 3, .8);
arp(0, ['D4', null, 'A4', 'E5', null, 'F#5', 'A4', null, 'E5', 'D5', 'G4', null, 'B4', 'F#5', null, 'D5', 'B4', 'A4']);
brush(.6, 1.7, .16, (k) => 2300 + 700 * Math.sin(k * TAU), (k) => Math.sin(Math.PI * k) ** .6 * (.65 + .35 * Math.sin(k * 130)), (k) => Math.sin(k * TAU) * .8);
block(2.4, 620, 1); thud(2.4, .5); pass(7.2);
// 2. Cipher: a light note for every letter that's marked.
pad(['B2', 'F#3', 'A3', 'D4'], 7.2, 3.9, .9); pad(['F#2', 'C#4', 'E4', 'A3'], 10.4, 3.7, .9); bass('B1', 7.2, 3, .8); bass('F#2', 10.4, 2.8, .7);
arp(7.2, ['B3', 'F#4', null, 'D4', 'A4', null, 'F#4', 'D4', 'C#4', null, 'A4', 'E4', null, 'C#4', 'F#4', null], .36);
['F#5', 'A5', 'C#6', 'E6', 'F#6'].forEach((n, i) => { piano(n, 8.4 + i * .4, .42, i * .3 - .6); block(8.4 + i * .4, 1500 + i * 120, .22, i * .3 - .6); });
pass(13.6);
// 3. The eye looks left, looks right, and closes. Then nothing, for a moment.
pad(['G2', 'D4', 'F#4', 'C#4'], 13.6, 4.3, 1); bass('G1', 13.6, 3.6, .9);
piano('G3', 13.6, .4); piano('D4', 14.0, .3); piano('C#5', 15.2, .4, -.6); piano('F#5', 16, .4, .6); piano('D5', 16.8, .3, .2);
piano('B4', 17.4, .34); piano('F#4', 17.6, .36); thud(17.6, .75); block(17.6, 300, .5);
piano('A3', 18.4, .26); pass(20);
// 4. The lock ticks, and its bolt falls.
pad(['E3', 'B3', 'D4', 'F#4'], 20, 2.8, .9); pad(['A2', 'E4', 'G4', 'B3'], 22.4, 3.6, 1); bass('E2', 20, 2.2, .8); bass('A1', 22.4, 3, .95);
for (let i = 0; i < 6; i++) block(20 + i * .4, i % 2 ? 1900 : 2300, .3, i % 2 ? .35 : -.35);
arp(20, ['E4', null, 'B4', null, 'D5', null], .34); arp(22.8, ['A4', 'E5', 'G4', null, 'B4', 'D5', null], .36);
thud(22.4, 1); block(22.4, 410, .9); put(22.4, .9, .1, .6, (t) => [1260, 1873, 2710, 3390].reduce((v, f, n) => v + Math.sin(TAU * f * t) * Math.exp(-t * (9 + n * 5)), 0) * .035); pass(25.6);
// 5. Q, C, H, A, T: up the scale, home on the last.
bass('D2', 25.6, 3.6, .7); pad(['D3', 'A3', 'F#4', 'E4'], 25.6, 6.2, 1);
[['D5', 'F#4'], ['E5', 'A4'], ['F#5', 'A4'], ['A5', 'D5'], ['D6', 'F#5']].forEach(([a, b], i) => { piano(a, 26.4 + i * B, .62, i * .25 - .5); piano(b, 26.4 + i * B, .34, .3 - i * .15); block(26.4 + i * B, 700 + i * 60, .3); });
bass('D1', 29.6, 2, .5); bass('D2', 29.6, 2, .8); ['D3', 'A3', 'E4'].forEach((n) => piano(n, 29.6, .42)); pass(32.1);

// The room: eight combs and four all-passes a side.
for (const c of [0, 1]) {
  const sum = new Float32Array(N), shift = c * 23;
  for (const d of [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617]) { const z = new Float32Array(d + shift); let low = 0; for (let i = 0, j = 0; i < N; i++, j = (j + 1) % z.length) { const y = z[j]; low = y * .62 + low * .38; z[j] = wet[c][i] + low * .84; sum[i] += y; } }
  for (const d of [556, 441, 341, 225]) { const z = new Float32Array(d + shift); for (let i = 0, j = 0; i < N; i++, j = (j + 1) % z.length) { const y = z[j], x = sum[i]; z[j] = x + y * .5; sum[i] = y - x; } }
  let hiss = 0;
  for (let i = 0; i < N; i++) { hiss += (noise() - hiss) * .35; const t = i / RATE; dry[c][i] = Math.tanh((dry[c][i] + sum[i] * .055 + hiss * .0016) * 1.5) * Math.min(1, t / .02, (LONG - t) / .9); }
}
const top = Math.max(...dry.map((d) => d.reduce((m, v) => Math.max(m, Math.abs(v)), 0))), out = Buffer.alloc(44 + N * 4);
out.write('RIFF', 0); out.writeUInt32LE(36 + N * 4, 4); out.write('WAVEfmt ', 8); out.writeUInt32LE(16, 16); out.writeUInt16LE(1, 20); out.writeUInt16LE(2, 22); out.writeUInt32LE(RATE, 24); out.writeUInt32LE(RATE * 4, 28); out.writeUInt16LE(4, 32); out.writeUInt16LE(16, 34); out.write('data', 36); out.writeUInt32LE(N * 4, 40);
for (let i = 0; i < N; i++) for (const c of [0, 1]) out.writeInt16LE(Math.round(dry[c][i] / top * .84 * 32767), 44 + i * 4 + c * 2);
writeFileSync(process.argv[2] ?? 'film.wav', out);
