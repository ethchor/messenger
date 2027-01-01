// The site's pictures. Scans from public archives (assets/archive, listed in
// credits.json) are cut and printed over flat fields of the app's inks, with
// Qchat's own shapes across the seam. `pictures` stand still; the film
// plays at the top of the landing page.
(() => {
  const C = {
    black: '#0d0d0c', ink: '#141413', cream: '#ebe8e2', paper: '#e6e1d4', white: '#f7f5ee',
    yellow: '#ffd23f', coral: '#ec7b53', blue: '#2e4f8a', sky: '#b9d3ff', teal: '#0f6767',
    mint: '#9edcb4', oxblood: '#7e2434', pink: '#f4a6d0', aubergine: '#583882', lilac: '#c9bdff',
    forest: '#2b6436', sand: '#d9c9a8',
  };
  const TAU = Math.PI * 2;
  const still = matchMedia('(prefers-reduced-motion: reduce)');

  // The same picture every time: a small seeded random.
  const seeded = (s) => () => ((s = Math.imul(s ^ (s >>> 15), 2246822519) + 0x9e3779b9 | 0) >>> 0) / 4294967296;

  function fit(canvas) {
    const r = canvas.getBoundingClientRect();
    if (!r.width || !r.height) return null;
    const d = Math.min(devicePixelRatio || 1, 2);
    const w = Math.round(r.width * d), h = Math.round(r.height * d);
    if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h; }
    const g = canvas.getContext('2d');
    g.setTransform(d, 0, 0, d, 0, 0);
    return { g, w: r.width, h: r.height };
  }

  // Paper: a speckled tile laid over everything printed.
  const grain = (() => {
    const c = document.createElement('canvas');
    c.width = c.height = 220;
    const g = c.getContext('2d'), px = g.createImageData(220, 220), rnd = seeded(7);
    for (let i = 0; i < px.data.length; i += 4) {
      const v = rnd();
      px.data[i] = px.data[i + 1] = px.data[i + 2] = v > .5 ? 255 : 0;
      px.data[i + 3] = Math.abs(v - .5) * 42;
    }
    g.putImageData(px, 0, 0);
    return c;
  })();
  function paper(g, w, h, seed = 3) {
    g.save();
    g.fillStyle = g.createPattern(grain, 'repeat');
    g.fillRect(0, 0, w, h);
    const rnd = seeded(seed);
    for (let i = 0; i < w * h / 9000; i++) {
      g.fillStyle = rnd() > .5 ? 'rgba(20,20,19,.35)' : 'rgba(255,255,255,.4)';
      g.beginPath(); g.arc(rnd() * w, rnd() * h, rnd() * 1.1 + .2, 0, TAU); g.fill();
    }
    g.restore();
  }
  const field = (g, x, y, w, h, c) => { g.fillStyle = c; g.fillRect(x, y, w, h); };
  function squares(g, x, y, w, h, s, c) {
    g.save(); g.beginPath(); g.rect(x, y, w, h); g.clip();
    g.strokeStyle = c; g.lineWidth = .7; g.beginPath();
    for (let i = x; i <= x + w; i += s) { g.moveTo(i, y); g.lineTo(i, y + h); }
    for (let j = y; j <= y + h; j += s) { g.moveTo(x, j); g.lineTo(x + w, j); }
    g.stroke(); g.restore();
  }
  function dots(g, x, y, w, h, s, c) {
    g.fillStyle = c;
    for (let j = y + s / 2; j < y + h; j += s) for (let i = x + s / 2; i < x + w; i += s) g.fillRect(i, j, 1.2, 1.2);
  }

  const outline = (g, path, c = C.ink, width = 1.8) => {
    g.strokeStyle = c; g.lineWidth = width; g.lineCap = 'round'; g.lineJoin = 'round';
    g.beginPath(); path(g); g.stroke();
  };
  function Q(g, x, y, size, ring = C.cream, tail = C.coral) {
    const s = size / 100;
    g.save(); g.translate(x - size / 2, y - size / 2); g.scale(s, s); g.lineCap = 'round';
    g.strokeStyle = ring; g.lineWidth = 12.99; g.beginPath(); g.arc(48.53, 48.53, 38.04, 0, TAU); g.stroke();
    g.strokeStyle = tail; g.lineWidth = 14.7; g.beginPath(); g.moveTo(64.31, 64.31); g.lineTo(88.65, 88.65); g.stroke();
    g.restore();
  }
  // The rosettes on banknotes.
  function rosette(g, x, y, r, { petals = 12, turns = 18, c = C.ink, width = .8, inner = .35 } = {}) {
    g.strokeStyle = c; g.lineWidth = width;
    for (let k = 0; k < turns; k++) {
      const a0 = k / turns * TAU / petals;
      g.beginPath();
      for (let i = 0; i <= 360; i++) {
        const a = i / 360 * TAU, q = (1 + Math.cos(petals * (a + a0))) / 2;
        const d = r * (inner + (1 - inner) * q);
        g[i ? 'lineTo' : 'moveTo'](x + Math.cos(a) * d, y + Math.sin(a) * d);
      }
      g.stroke();
    }
  }
  const caption = (g, t, x, y, c = C.ink, size = 11, a = 0) => {
    g.save(); g.translate(x, y); g.rotate(a); g.fillStyle = c; g.font = `italic ${size}px Newsreader, Georgia, serif`; g.fillText(t, 0, 0); g.restore();
  };

  // ---- Scans -------------------------------------------------------------

  const base = document.currentScript?.src.replace(/[^/]*$/, '') || 'assets/';
  const scans = {};
  function scan(name) {
    return scans[name] ??= new Promise((done, fail) => {
      const i = new Image(); i.onload = () => { scans[name].image = i; done(i); }; i.onerror = fail;
      i.src = window.QCHAT_SCANS?.[name] ?? `${base}archive/${name}.jpg`;
    });
  }
  // Prints part of a scan into a box, filling it. `at` is the point to keep in
  // the middle, `zoom` how far past filling. Black ink sinks into the field
  // under it, as on paper; `mode` 'source-over' keeps the scan's own colours.
  function lay(g, name, x, y, w, h, { at = [.5, .5], zoom = 1, mode = 'multiply', fit: whole = false, alpha = 1 } = {}) {
    const i = scans[name]?.image; if (!i) return null;
    const s = (whole ? Math.min : Math.max)(w / i.width, h / i.height) * zoom, iw = i.width * s, ih = i.height * s;
    let dx = x + w / 2 - iw * at[0], dy = y + h / 2 - ih * at[1];
    if (!whole) { dx = Math.min(x, Math.max(x + w - iw, dx)); dy = Math.min(y, Math.max(y + h - ih, dy)); }
    g.save(); g.beginPath(); g.rect(x, y, w, h); g.clip(); g.globalCompositeOperation = mode; g.globalAlpha = alpha;
    g.drawImage(i, dx, dy, iw, ih); g.restore();
    return { x: (u) => dx + u * iw, y: (v) => dy + v * ih, s };
  }
  const disc = (g, x, y, r, c) => { g.fillStyle = c; g.beginPath(); g.arc(x, y, r, 0, TAU); g.fill(); };
  const needs = { cipher: ['cipher'], padlock: ['padlock'], match: ['xray'], wave: ['trumpet'], hands: ['hands'], vanish: ['moon'], messenger: ['messenger'], lock: ['lock'], ear: ['ear'], smiths: ['locksmiths'], eye: ['eye'], peep: ['postoffice'] };

  const pictures = {
    // Writing by cipher, 1807, with the letters of our own name picked out.
    cipher(g, w, h) {
      const seam = w * .68;
      field(g, 0, 0, seam, h, C.paper); field(g, seam, 0, w, h, C.blue);
      g.globalAlpha = .9;
      const s = Math.min(w, h) * .085, rnd = seeded(21);
      for (const [x, y] of [[.12, .2], [.3, .2], [.48, .37], [.2, .55], [.55, .62], [.38, .8]]) disc(g, w * x + rnd() * 9, h * y, s, C.yellow);
      g.globalAlpha = 1;
      lay(g, 'cipher', 0, 0, seam, h, { at: [.42, .3], zoom: 1.25 });
      g.strokeStyle = 'rgba(185,211,255,.35)'; g.lineWidth = 1; g.beginPath(); for (let y = 8; y < h; y += 9) { g.moveTo(seam, y); g.lineTo(w, y); } g.stroke();
      Q(g, seam + (w - seam) * .5, h * .5, Math.min((w - seam) * .72, h * .5));
    },
    // A padlock cut open, 19th century: the key to your chats is yours.
    padlock(g, w, h) {
      const seam = w * .46;
      field(g, 0, 0, seam, h, C.white); squares(g, 0, 0, seam, h, 15, 'rgba(46,79,138,.28)');
      field(g, seam, 0, w - seam, h, C.yellow);
      lay(g, 'padlock', 0, 0, w, h, { fit: true, zoom: w > h * 1.3 ? 1.12 : 1.16 });
    },
    // One hand, two halves: a safety number matches, or it doesn't.
    match(g, w, h) {
      const seam = w / 2, r = Math.min(w, h) * .62;
      field(g, 0, 0, seam, h, C.mint); field(g, seam, 0, w, h, C.pink);
      for (const [x, c] of [[0, 'rgba(15,103,103,.5)'], [seam, 'rgba(126,36,52,.45)']]) { g.save(); g.beginPath(); g.rect(x, 0, seam, h); g.clip(); rosette(g, seam, h * .5, r, { petals: 14, turns: 9, c, width: .8 }); g.restore(); }
      const p = lay(g, 'xray', 0, 0, w, h, { at: [.5, w > h ? .36 : .5], zoom: w > h ? .78 : 1, fit: w <= h });
      if (p) { const i = scans.xray.image; outline(g, (q) => q.ellipse(p.x(.642), p.y(.338), i.width * p.s * .068, i.width * p.s * .022, .2, 0, TAU), C.coral, Math.max(3, i.width * p.s * .014)); }
    },
    // “I wish you a happy New Ear!”: shouting, and how we'd rather do it.
    wave(g, w, h) {
      const tall = h > w, sx = tall ? w : w * .56, sy = tall ? h * .6 : h;
      field(g, 0, 0, w, h, C.blue); field(g, 0, 0, sx, sy, '#f0c9a4');
      lay(g, 'trumpet', 0, 0, sx, sy, { at: [.5, .42], zoom: 1.02 });
      const x0 = tall ? 0 : sx, y0 = tall ? sy : 0, W = w - x0, H = h - y0, mid = y0 + H / 2, lw = Math.max(3.5, w * .011);
      g.lineCap = 'round'; g.lineWidth = lw;
      for (let x = x0 + lw * 2, n = 0; x < w - lw; x += lw * 2.3, n++) {
        const a = Math.abs(Math.sin(n * .9) * (.45 + .55 * Math.sin(n * .23 + 1)) * Math.sin(n * .11 + .5)) * H * .36 + 2;
        g.strokeStyle = (x - x0) / W < .46 ? C.yellow : C.sky; g.beginPath(); g.moveTo(x, mid - a); g.lineTo(x, mid + a); g.stroke();
      }
    },
    // The alphabet on the fingers: a language for whoever is in on it.
    hands(g, w, h) {
      const n = w > h ? 5 : 3, m = w > h ? 3 : 4, cs = [C.yellow, C.white, C.pink, C.white, C.mint, C.white, C.coral, C.white, C.sky, C.white, C.lilac];
      const i = scans.hands?.image, cw = w / n, ch = h / m;
      for (let b = 0; b < m; b++) for (let a = 0; a < n; a++) {
        field(g, a * cw, b * ch, cw + 1, ch + 1, cs[(a + b * n) * 1 % cs.length]);
        if (!i) continue;
        const q = (a + b * n) % 15, sw = i.width / 3, sh = i.height * .158, sx = (q % 3) * sw, sy = i.height * .025 + (q / 3 | 0) * sh, s = Math.max(cw / sw, ch / sh);
        g.save(); g.beginPath(); g.rect(a * cw, b * ch, cw, ch); g.clip(); g.globalCompositeOperation = 'multiply';
        g.drawImage(i, sx + sw * .05, sy + sh * .08, sw * .9, sh * .84, a * cw + cw / 2 - sw * s * .45, b * ch + ch / 2 - sh * s * .42, sw * .9 * s, sh * .84 * s); g.restore();
      }
    },
    // The moon of 1806, coming apart: it was there, and then it wasn't.
    vanish(g, w, h) {
      field(g, 0, 0, w, h, C.aubergine); field(g, 0, 0, w, h * .2, C.lilac);
      const cx = w * .46, cy = h * .56, R = Math.min(w, h) * .4, s = Math.max(5, R / 19), rnd = seeded(11), i = scans.moon?.image;
      if (i) { g.save(); g.beginPath(); g.arc(cx, cy, R, 0, TAU); g.clip(); g.beginPath(); g.rect(cx - R, cy - R, R * 1.02, R * 2); g.clip(); g.drawImage(i, cx - R * 1.018, cy - R * 1.018, R * 2.036, R * 2.036); g.restore(); }
      for (let y = cy - R; y < cy + R; y += s) for (let x = cx + R * .03; x < cx + R; x += s) {
        if (Math.hypot(x - cx, y - cy) > R) continue;
        const gone = Math.max(0, (x - cx) / R - .12) ** 1.35; if (rnd() < gone * .5) continue;
        g.globalAlpha = 1 - gone * .3; disc(g, x + gone * rnd() * R * .75, y - gone * rnd() * R * .6, s * .47 * (1 - gone * .55), C.white);
      }
      g.globalAlpha = 1;
    },
    // A messenger with a sealed letter, painted in India in the 1800s.
    messenger(g, w, h) {
      const tall = h >= w, seam = tall ? 0 : w * .36, y = tall ? h * .17 : 0;
      field(g, 0, 0, w, h, C.pink);
      lay(g, 'messenger', seam, y, w - seam, h - y, { at: [.57, tall ? .55 : .47], zoom: tall ? 1.06 : 1, mode: 'source-over' });
      if (!tall) { g.strokeStyle = C.oxblood; g.lineWidth = Math.max(4, w * .007); for (let i = -3; i <= 3; i++) { g.beginPath(); for (let x = 0; x <= seam; x += 4) g[x ? 'lineTo' : 'moveTo'](x, h * .5 + i * h * .09 + Math.sin(x * .05) * h * .028); g.stroke(); } Q(g, seam * .5, h * .5, seam * .5, C.ink); }
      else for (let i = 0; i < w / 16 + 1; i++) disc(g, i * 16, y, 4.6, C.pink);
    },
    lock(g, w, h) {
      field(g, 0, 0, w, h, C.pink); field(g, w * .62, 0, w, h, C.paper); field(g, 0, h * .78, w, h, C.coral);
      lay(g, 'lock', 0, 0, w, h, { at: [.5, .45] });
    },
    // A map of the ear, 1815: we listen.
    ear(g, w, h) {
      field(g, 0, 0, w, h, C.sky); field(g, 0, 0, w * .36, h, C.yellow); dots(g, w * .36, 0, w, h, 16, 'rgba(20,20,19,.3)');
      lay(g, 'ear', 0, 0, w, h, { at: [.5, .46], zoom: 1 });
    },
    // Locksmiths at work, 1568.
    smiths(g, w, h) {
      field(g, 0, 0, w, h, C.mint); field(g, 0, 0, w * .4, h, C.cream); field(g, w * .4, h * .7, w, h, C.yellow);
      lay(g, 'locksmiths', 0, 0, w, h, { at: [.5, .42] });
    },
    // All-seeing, 1820. The eye we don't have.
    eye(g, w, h) {
      field(g, 0, 0, w, h, C.black); const seam = w > h ? w * .5 : w;
      lay(g, 'eye', 0, 0, seam, h, { at: [.52, .47], zoom: 1.55, mode: 'source-over' });
      if (seam < w) { field(g, seam, 0, w, h, C.yellow); const r = Math.min((w - seam) * .3, h * .3); disc(g, seam + (w - seam) / 2, h / 2, r, C.ink); g.strokeStyle = C.yellow; g.lineWidth = r * .09; g.beginPath(); g.moveTo(seam + (w - seam) / 2 - r * 1.3, h / 2); g.lineTo(seam + (w - seam) / 2 + r * 1.3, h / 2); g.stroke(); }
      else { field(g, 0, h * .78, w, h, C.yellow); }
    },
    peep(g, w, h) { field(g, 0, 0, w, h, C.cream); field(g, 0, 0, w * .3, h, C.yellow); lay(g, 'postoffice', 0, 0, w, h, { at: [.64, .34], zoom: w > h ? 1 : 1.05 }); },
    // Live location: hills as contour lines, and one person on them.
    contours(g, w, h) {
      const band = h * .2;
      field(g, 0, 0, w, h, '#cfd9bf'); field(g, 0, h - band, w, band, C.forest);
      const H = (x, y) => Math.exp(-(((x - .34) / .3) ** 2 + ((y - .36) / .22) ** 2)) + .75 * Math.exp(-(((x - .82) / .26) ** 2 + ((y - .68) / .25) ** 2)) + .09 * Math.sin(x * 7 + y * 4) + .07 * Math.cos(y * 9 - x * 3);
      const n = 90, m = Math.round(n * (h - band) / w), cw = w / n, ch = (h - band) / m;
      const v = Array.from({ length: m + 1 }, (_, j) => Array.from({ length: n + 1 }, (_, i) => H(i / n, j / m)));
      for (let l = 0, k = 0; l < 1.15; l += .055, k++) {
        g.strokeStyle = C.ink; g.lineWidth = k % 5 ? .7 : 1.6; g.beginPath();
        for (let j = 0; j < m; j++) for (let i = 0; i < n; i++) {
          const a = v[j][i], b = v[j][i + 1], c = v[j + 1][i + 1], d = v[j + 1][i], p = [];
          if (a > l !== b > l) p.push([i + (l - a) / (b - a), j]);
          if (b > l !== c > l) p.push([i + 1, j + (l - b) / (c - b)]);
          if (d > l !== c > l) p.push([i + (l - d) / (c - d), j + 1]);
          if (a > l !== d > l) p.push([i, j + (l - a) / (d - a)]);
          for (let q = 0; q + 1 < p.length; q += 2) { g.moveTo(p[q][0] * cw, p[q][1] * ch); g.lineTo(p[q + 1][0] * cw, p[q + 1][1] * ch); }
        }
        g.stroke();
      }
      const x = w * .6, y = h * .44, r = Math.min(w, h) * .13;
      g.globalAlpha = .85; g.fillStyle = C.yellow; g.beginPath(); g.arc(x, y, r, 0, TAU); g.fill(); g.globalAlpha = 1;
      g.fillStyle = C.coral; g.beginPath(); g.arc(x, y, r * .3, 0, TAU); g.fill(); outline(g, (p) => p.arc(x, y, r * .3, 0, TAU), C.white, 2.5);
      for (let i = 0; i < 9; i++) field(g, w * .08 + i * w * .07, h - band * .56, w * .07, 6, i % 2 ? C.forest : C.cream);
      outline(g, (p) => p.rect(w * .08, h - band * .56, w * .63, 6), C.cream, 1);
    },
    // A working drawing of the three places Qchat lives.
    devices(g, w, h) {
      field(g, 0, 0, w, h, '#26457e'); squares(g, 0, 0, w, h, 18, 'rgba(185,211,255,.16)'); squares(g, 0, 0, w, h, 90, 'rgba(185,211,255,.28)');
      const u = Math.min(w / 11, h / 7), ox = w / 2, oy = h * .52, rr = (p, x, y, W, H, r) => p.roundRect(ox + x * u, oy + y * u, W * u, H * u, r * u), c = C.white;
      outline(g, (p) => { rr(p, -2.5, -2.1, 5.4, 3.5, .2); rr(p, -2.35, -1.95, 5.1, 3.2, .1); rr(p, -3.1, 1.4, 6.6, .28, .12); }, c, 1.5);
      for (const x of [-4.6, 3.3]) { g.fillStyle = '#26457e'; g.beginPath(); rr(g, x, -1.2, 1.5, 3.1, .28); g.fill(); outline(g, (p) => { rr(p, x, -1.2, 1.5, 3.1, .28); rr(p, x + .09, -1.11, 1.32, 2.92, .2); }, c, 1.5); }
      outline(g, (p) => { rr(p, -4.1, -.98, .5, .14, .07); p.moveTo(ox + 4.11 * u, oy - .9 * u); p.arc(ox + 4.05 * u, oy - .9 * u, .06 * u, 0, TAU); }, c, 1.1);
      g.setLineDash([3, 4]); outline(g, (p) => { p.moveTo(ox - 3.1 * u, oy - .3 * u); p.quadraticCurveTo(ox - 2.7 * u, oy - .9 * u, ox - .5 * u, oy - .4 * u); p.moveTo(ox + .9 * u, oy - .4 * u); p.quadraticCurveTo(ox + 2.6 * u, oy - .9 * u, ox + 3.3 * u, oy - .2 * u); }, C.yellow, 1.6); g.setLineDash([]);
      Q(g, ox + .2 * u, oy - .35 * u, 1.3 * u, C.cream); Q(g, ox - 3.85 * u, oy + .35 * u, .7 * u, C.cream); Q(g, ox + 4.05 * u, oy + .35 * u, .7 * u, C.cream);
      outline(g, (p) => { const y = oy + 2.35 * u; p.moveTo(ox - 4.6 * u, y - 5); p.lineTo(ox - 4.6 * u, y + 5); p.moveTo(ox - 4.6 * u, y); p.lineTo(ox + 4.8 * u, y); p.moveTo(ox + 4.8 * u, y - 5); p.lineTo(ox + 4.8 * u, y + 5); }, C.sky, 1);
      for (const [t, x] of [['iPhone', -3.85], ['Mac', .2], ['Android', 4.05]]) { g.textAlign = 'center'; caption(g, t, ox + x * u, oy + 2.8 * u, C.sky, Math.max(12, u * .24)); }
      g.textAlign = 'start';
    },
  };

  // ---- The film -----------------------------------------------------------

  // “One peep was enough”, 1832: three women at the post read a sealed letter
  // that isn't theirs. The Q goes round the letter, and through it there's
  // only cipher, an eye that has to close, a lock, and our name on the
  // fingers. Then it starts again. Twelve pictures a second, as old films had.
  // The cuts are on the beats of film.mp3 (../score.mjs).
  const ease = (v) => { const k = Math.max(0, Math.min(1, v)); return k * k * (3 - 2 * k); };
  const PASS = 1.1; // how long the ring takes from one scene to the next
  function ring(g, x, y, r, round = 1, tail = 1) {
    g.lineCap = 'round'; const k = r / 38.04;
    if (round > .01) { g.strokeStyle = C.yellow; g.lineWidth = 9 * k; g.beginPath(); g.arc(x, y, r, -Math.PI / 2, -Math.PI / 2 + TAU * round); g.stroke(); }
    if (tail > .01) { g.strokeStyle = C.coral; g.lineWidth = 11 * k; g.beginPath(); g.moveTo(x + 15.78 * k, y + 15.78 * k); g.lineTo(x + (15.78 + 24.34 * tail) * k, y + (15.78 + 24.34 * tail) * k); g.stroke(); }
  }
  const SPELL = [['spell-q', C.lilac, 1, 0], ['spell-c', C.pink, 1, 0], ['spell-h', C.mint, 0, 0], ['spell-a', C.sky, .5, 1], ['spell-t', C.coral, 0, 1]];
  const scenes = [
    { long: 7.2, needs: 'postoffice', draw(g, x, y, w, h, t) {
      field(g, x, y, w, h, '#efe6d6');
      const p = lay(g, 'postoffice', x, y, w, h, { at: [.62, .36 - ease(t / 7) * .05], zoom: (h > w * 1.3 ? 1.1 : 1.12) + ease(t / 7) * .2 });
      if (!p) return null;
      const at = { x: p.x(.632), y: p.y(.258), r: scans.postoffice.image.width * p.s * .103 };
      ring(g, at.x, at.y, at.r, ease((t - .6) / 1.75), ease((t - 2.3) / .25));
      return at;
    } },
    { long: 6.4, needs: 'cipher', draw(g, x, y, w, h, t) {
      field(g, x, y, w, h, C.paper);
      const at = [.3 + t * .034, .2 + t * .027], i = scans.cipher?.image, s = Math.max(w, h) * .05;
      // The yellow goes under the ink, so the spots move with the paper.
      if (i) {
        const k = Math.max(w / i.width, h / i.height) * 1.7, X = (u) => x + w / 2 + (u - at[0]) * i.width * k, Y = (v) => y + h / 2 + (v - at[1]) * i.height * k;
        [[.28, .1], [.55, .19], [.33, .36], [.62, .5], [.42, .6]].forEach(([u, v], n) => { const b = ease((t - 1.15 - n * .4) / .15); if (b) disc(g, X(u), Y(v), s * b, C.yellow); });
        g.save(); g.beginPath(); g.rect(x, y, w, h); g.clip(); g.globalCompositeOperation = 'multiply'; g.drawImage(i, X(0), Y(0), i.width * k, i.height * k); g.restore();
      }
      return { x: x + w * .5, y: y + h * .5, r: 0 };
    } },
    { long: 6.4, needs: 'eye', draw(g, x, y, w, h, t) {
      field(g, x, y, w, h, C.black);
      const look = t < 1.6 ? 0 : t < 2.4 ? -1 : t < 3.2 ? 1 : 0;
      lay(g, 'eye', x, y, w, h, { at: [.505 + look * .012, .462], zoom: (w > h ? 1.9 : 2.3) + t * .09, mode: 'source-over' });
      // It closes, and stays closed.
      const shut = ease((t - 3.6) / .4) * h / 2;
      field(g, x, y, w, shut, C.pink); field(g, x, y + h - shut, w, shut, C.pink);
      if (shut > h * .49) {
        const r = Math.min(w, h) * .26, X = x + w / 2, Y = y + h / 2;
        outline(g, (p) => { p.arc(X, Y - r * .55, r, .2 * Math.PI, .8 * Math.PI); for (let n = 0; n < 7; n++) { const a = (.24 + n * .0867) * Math.PI; p.moveTo(X + Math.cos(a) * r, Y - r * .55 + Math.sin(a) * r); p.lineTo(X + Math.cos(a) * r * 1.24, Y - r * .55 + Math.sin(a) * r * 1.24); } }, C.ink, r * .075);
      }
      return { x: x + w / 2, y: y + h / 2, r: 0 };
    } },
    { long: 5.6, needs: 'padlock', draw(g, x, y, w, h, t) {
      // The bolt falls, and the paper changes colour.
      const fell = t > 2.36, knock = t > 2.36 && t < 2.56 ? h * .012 : 0;
      field(g, x, y, w, h, fell ? C.mint : C.sky); squares(g, x, y, w, h, 22, 'rgba(20,20,19,.14)');
      lay(g, 'padlock', x, y + knock, w, h, { at: [.52, .47], zoom: 1.02 + t * .02 });
      return { x: x + w * .5, y: y + h * .5, r: 0 };
    } },
    // Q, C, H, A, T, on the fingers, a letter a beat. Every arm comes in from
    // the edge its engraver cut it off at.
    { long: 6.4, needs: 'spell-q', draw(g, x, y, w, h, t) {
      const n = Math.min(4, Math.max(0, Math.floor((t - .76) / .8))), [name, c, ax, ay] = SPELL[n], i = scans[name]?.image;
      field(g, x, y, w, h, c); if (!i) return null;
      const since = t - .76 - n * .8, s = Math.min(w / i.width, h * .97 / i.height) * (since < 0 ? 1 : 1 + .05 * Math.exp(-since * 7));
      g.save(); g.beginPath(); g.rect(x, y, w, h); g.clip(); g.globalCompositeOperation = 'multiply';
      g.drawImage(i, x + (w - i.width * s) * ax, y + (h - i.height * s) * ay, i.width * s, i.height * s); g.restore();
      return { x: x + w / 2, y: y + h / 2, r: 0 };
    } },
  ];
  const LONG = scenes.reduce((sum, s) => sum + s.long, 0);
  // A scene that's all there: the ring round the letter.
  const STILL = 3600;

  // Draws the film at `ms` and says which scene the words should go with.
  function film({ g, w, h }, ms) {
    const tall = innerWidth <= 760, x = tall ? 0 : w * .42, y = tall ? h * .49 : 0, W = w - x, H = h - y;
    const step = Math.floor(ms / 83), jolt = Math.sin(step * 12.9898) * .7;
    let t = (step * .083) % LONG, n = 0;
    while (t >= scenes[n].long) t -= scenes[n++].long;
    field(g, 0, 0, w, h, C.yellow);
    g.save(); g.beginPath(); g.rect(x, y, W, H); g.clip(); g.translate(0, jolt);
    const from = scenes[n].draw(g, x, y - 2, W, H + 4, t), k = (t - scenes[n].long + PASS) / PASS;
    if (k > 0 && from) {
      // Through the ring into the next scene, which has already begun.
      const far = Math.hypot(W, H) * .95, r = from.r + (far - from.r) * k ** 2.4, next = scenes[(n + 1) % scenes.length];
      g.save(); g.beginPath(); g.arc(from.x, from.y, r, 0, TAU); g.clip(); next.draw(g, x, y - 2, W, H + 4, 0); g.restore();
      if (r > 1) ring(g, from.x, from.y, r);
    }
    g.restore();
    paper(g, w, h, 9 + step % 5);
    return k > .6 ? (n + 1) % scenes.length : n;
  }

  // ---- Putting them on the page -------------------------------------------

  function print(canvas) {
    const wait = (needs[canvas.dataset.art] || []).filter((n) => !scans[n]?.image);
    if (wait.length) { Promise.all(wait.map(scan)).then(() => print(canvas), () => {}); }
    const f = fit(canvas); if (!f) return;
    pictures[canvas.dataset.art](f.g, f.w, f.h);
    paper(f.g, f.w, f.h, canvas.dataset.art.length);
  }
  const sizes = new ResizeObserver((all) => all.forEach((e) => print(e.target)));
  const printAll = () => document.querySelectorAll('canvas[data-art]').forEach((c) => { print(c); sizes.observe(c); });
  printAll();
  document.fonts?.ready.then(printAll);

  for (const canvas of document.querySelectorAll('canvas[data-film]')) {
    const says = canvas.parentNode.querySelectorAll('.say'), sound = canvas.parentNode.querySelector('audio');
    let on = !still.matches, seen = true, loud = false, heard = false, t = on ? 0 : STILL, last = 0;
    const draw = () => {
      const f = fit(canvas); if (!f) return;
      const n = film(f, t); says.forEach((s, i) => s.classList.toggle('on', i === n));
    };
    // The sound runs only while the film does, and then the film keeps to it.
    const hear = () => {
      if (loud && on && seen && !document.hidden) { if (sound.paused) { sound.currentTime = (t / 1000) % LONG; sound.play().catch(() => { loud = false; canvas.film.changed?.(); }); } }
      else sound?.pause();
    };
    const loop = (now) => {
      // It starts once the first picture is there.
      if (on && seen && scans.postoffice.image && now - last > 82) {
        t = loud && !sound.paused && sound.currentTime > 0 ? sound.currentTime * 1000 : t + Math.min(now - last, 120);
        last = now; draw();
      }
      requestAnimationFrame(loop);
    };
    new IntersectionObserver(([e]) => { seen = e.isIntersecting; hear(); }).observe(canvas);
    document.addEventListener('visibilitychange', hear);
    new ResizeObserver(draw).observe(canvas);
    document.fonts?.ready.then(draw);
    canvas.film = { draw, play(v) { on = v; hear(); }, show(ms) { t = ms; on = false; hear(); draw(); }, get playing() { return on; }, get loud() { return loud; },
      // The first time, the music starts at its beginning, and so does the film.
      listen(v) { loud = v; if (v) { on = true; if (!heard) t = 0; heard = true; } hear(); } };
    for (const name of [...scenes.map((s) => s.needs), ...SPELL.map(([n]) => n)]) scan(name).then(draw, () => {});
    draw(); requestAnimationFrame(loop);
  }
})();
