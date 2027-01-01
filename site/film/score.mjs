// The film's sound, made from nothing: a felt piano, a brush, a lock.
//   node site/score.mjs out.wav && ffmpeg -i out.wav -b:a 112k site/assets/film.mp3
// One beat is 0.8 seconds, and the film's cuts are on beats (`scenes` in
// assets/art.js): change both together.
import { writeFileSync } from 'node:fs';
const RATE = 44100, LONG = 25, N = RATE * LONG, TAU = Math.PI * 2;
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
// A mallet: softer than the piano, for the two notes that keep coming back.
const mallet = (name, at, loud = .5, pan = 0) => { const f = hz(name); put(at, 2.2, pan, .8, (t) => (Math.sin(TAU * f * t) * Math.exp(-t * 3.2) + .22 * Math.sin(TAU * f * 3.93 * t) * Math.exp(-t * 16) + .3 * Math.sin(TAU * f * .5 * t) * Math.exp(-t * 4)) * .15 * loud * Math.min(1, t / .004)); };
const rise = (at, long, loud) => brush(at, long, loud, (k) => 260 + 3000 * k ** 2, (k) => k < .93 ? (k / .93) ** 2.4 : (1 - (k - .93) / .07) ** 2);
// Every cut: a card laid on a table.
const CUTS = [3, 4, 4.5, 5, 6.5, 7, 8, 9, 9.5, 12, 12.5, 13.5, 14.5, 15.5, 16.5, 17, 18, 18.5, 19, 19.5, 20, 20.5];
CUTS.forEach((at, i) => { brush(at - .015, .09, .2 + i * .006, (k) => 2600 - 1700 * k, (k) => (1 - k) ** 2, () => i % 2 ? .35 : -.35); block(at, 230 + (i % 3) * 36, .3 + i * .012); });

// Two notes, every half second, and always a little more beneath them.
const low = ['F#5', 'B4'], chords = [
  [0, 5, null, ['B3', 'F#4']], [5, 4.5, 'G2', ['G3', 'D4', 'B4']], [9.5, 2.5, 'E2', ['E3', 'B3', 'G4']], [12, 2.5, 'F#2', ['F#3', 'A3', 'E4']],
  [14.5, 2, 'G2', ['G3', 'D4', 'A4']], [16.5, 2, 'A2', ['A3', 'E4', 'B4']], [18.5, 1.5, 'B2', ['B3', 'F#4', 'D5']], [20, 1, 'A2', ['A3', 'E4', 'C#5']],
];
for (let n = 0; n < 42; n++) { const at = n * .5, k = n / 42; mallet(low[n % 2], at, .26 + k * .5, n % 2 ? .3 : -.3); if (at >= 5 && n % 2 === 0) mallet('D5', at + .25, .2 + k * .2, .1); if (at >= 9.5 && n % 4 === 1) mallet('A5', at + .25, .18 + k * .2, -.45); if (at >= 14.5) mallet(n % 2 ? 'F#4' : 'B4', at + .25, .2 + k * .2, .45); }
chords.forEach(([at, long, b, ch], i) => { pad(ch, at, long + .5, .45 + i * .24); if (b) { for (let t = 0; t < long - .1; t += i < 4 ? 1 : .5) bass(b, at + t, i < 4 ? .9 : .42, .4 + i * .09); } });
// The ring is drawn round the letter.
brush(.45, 1, .05, (k) => 2300 + 700 * Math.sin(k * TAU), (k) => Math.sin(Math.PI * k) ** .6 * (.65 + .35 * Math.sin(k * 130)), (k) => Math.sin(k * TAU) * .8); thud(1.6, .3); block(1.6, 620, .7); rise(2, 1, .05);
// Spinning discs click; the sun goes dark under a long low note; the lock falls.
for (let t = 5; t < 6.45; t += .25) block(t, 1900, .14, .4); for (let t = 7; t < 7.95; t += 1 / 6) block(t, 2300, .1, -.4);
put(9.5, 2.9, 0, .5, (t) => (Math.sin(TAU * 41.2 * t) + .4 * Math.sin(TAU * 82.4 * t + Math.sin(t * 9) * .5)) * .05 * Math.min(1, t / 1.6) * Math.min(1, (2.9 - t) / .5));
thud(13.5, .5); put(14.95, 1.2, .2, .7, (t) => [1568, 2349, 3136].reduce((v, f, n) => v + Math.sin(TAU * f * t) * Math.exp(-t * (4 + n * 3)), 0) * .03);
thud(17.5, .9); block(17.5, 410, .9);
// Q, C, H, A, T.
[['D5', 'F#4'], ['E5', 'A4'], ['F#5', 'B4'], ['A5', 'D5'], ['B5', 'E5']].forEach(([a, b], i) => { piano(a, 18.5 + i * .5, .5 + i * .05, i * .2 - .4); piano(b, 18.5 + i * .5, .34, .3 - i * .15); thud(18.5 + i * .5, .28 + i * .06); });
rise(19.6, 1.4, .12);
// Nothing but the pen. Then home.
brush(21.1, .85, .045, (k) => 1900 + 600 * Math.sin(k * TAU), (k) => Math.sin(Math.PI * k) ** .6 * (.65 + .35 * Math.sin(k * 110)), (k) => Math.sin(k * TAU) * .8);
thud(22.04, .8); block(22.04, 620, .7); bass('D2', 22.04, 2.6, 1); bass('D1', 22.04, 2.4, .5); pad(['D3', 'A3', 'E4', 'F#4'], 21.95, 3, 2);
['D3', 'A3', 'F#4', 'A4', 'E5'].forEach((n, i) => piano(n, 22.04 + i * .022, .5, i * .2 - .4)); mallet('F#5', 23.04, .36, -.3); mallet('B4', 23.54, .28, .3); mallet('F#5', 24.04, .2, -.3); mallet('A5', 24.5, .14, .2);

// The room: eight combs and four all-passes a side.
for (const c of [0, 1]) {
  const sum = new Float32Array(N), shift = c * 23;
  for (const d of [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617]) { const z = new Float32Array(d + shift); let low = 0; for (let i = 0, j = 0; i < N; i++, j = (j + 1) % z.length) { const y = z[j]; low = y * .62 + low * .38; z[j] = wet[c][i] + low * .84; sum[i] += y; } }
  for (const d of [556, 441, 341, 225]) { const z = new Float32Array(d + shift); for (let i = 0, j = 0; i < N; i++, j = (j + 1) % z.length) { const y = z[j], x = sum[i]; z[j] = x + y * .5; sum[i] = y - x; } }
  for (let i = 0; i < N; i++) { const t = i / RATE; if (t > 20.93 && t < 21.1) sum[i] *= 1 - (t - 20.93) / .17 * .94; else if (t >= 21.1 && t < 22) sum[i] *= .06; }
  let hiss = 0;
  for (let i = 0; i < N; i++) { hiss += (noise() - hiss) * .35; const t = i / RATE; dry[c][i] = Math.tanh((dry[c][i] * (t > 20.95 && t < 21.08 ? Math.max(0, 1 - (t - 20.95) / .05) : 1) + sum[i] * .055 + hiss * .0016) * 1.5) * Math.min(1, t / .02, (LONG - t) / .5); }
}
const top = Math.max(...dry.map((d) => d.reduce((m, v) => Math.max(m, Math.abs(v)), 0))), out = Buffer.alloc(44 + N * 4);
out.write('RIFF', 0); out.writeUInt32LE(36 + N * 4, 4); out.write('WAVEfmt ', 8); out.writeUInt32LE(16, 16); out.writeUInt16LE(1, 20); out.writeUInt16LE(2, 22); out.writeUInt32LE(RATE, 24); out.writeUInt32LE(RATE * 4, 28); out.writeUInt16LE(4, 32); out.writeUInt16LE(16, 34); out.write('data', 36); out.writeUInt32LE(N * 4, 40);
for (let i = 0; i < N; i++) for (const c of [0, 1]) out.writeInt16LE(Math.round(dry[c][i] / top * .84 * 32767), 44 + i * 4 + c * 2);
writeFileSync(process.argv[2] ?? 'film.wav', out);
