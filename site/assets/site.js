// What moves and opens. Everything can be read without it.
(() => {
  const $ = (s, r = document) => r.querySelector(s), $$ = (s, r = document) => [...r.querySelectorAll(s)];
  const top = $('.top'), still = matchMedia('(prefers-reduced-motion: reduce)');

  // On scroll: the name folds into the Q, the film grows to the edges, and the
  // bar takes the colour of what's under it.
  function onScroll() {
    top.classList.toggle('scrolled', scrollY > 40);
    for (const film of $$('.film')) {
      const r = film.getBoundingClientRect();
      if (r.height) film.style.setProperty('--p', still.matches ? 0 : Math.max(0, Math.min(1, (innerHeight * .42 - r.top) / (innerHeight * .34))).toFixed(3));
    }
    const under = $$('.band-dark, .site-end').some((e) => { const r = e.getBoundingClientRect(); return r.height && r.top <= 40 && r.bottom > 40; });
    top.classList.toggle('dark', under && $('.sheet').hidden);
  }
  addEventListener('scroll', onScroll, { passive: true }); addEventListener('resize', onScroll); onScroll();

  // One menu or card open at a time; a click elsewhere or Escape closes it.
  const pops = $$('.drop, .proof');
  for (const d of pops) d.addEventListener('toggle', () => { if (d.open) for (const o of pops) if (o !== d) o.open = false; });
  addEventListener('click', (e) => { for (const d of pops) if (d.open && !d.contains(e.target)) d.open = false; });
  addEventListener('keydown', (e) => { if (e.key === 'Escape') for (const d of pops) if (d.open) { d.open = false; $('summary', d).focus(); } });

  const sheet = $('.sheet'), more = $('#more');
  const setSheet = (open) => { sheet.hidden = !open; more.setAttribute('aria-expanded', open); document.body.style.overflow = open ? 'hidden' : ''; onScroll(); };
  more.addEventListener('click', () => setSheet(sheet.hidden));
  sheet.addEventListener('click', (e) => e.target.closest('a') && setSheet(false));
  addEventListener('keydown', (e) => { if (e.key === 'Escape' && !sheet.hidden) { setSheet(false); more.focus(); } });

  // The film's buttons: pause, and sound, which is off until you ask for it.
  // Each part has its own words (F in ../film/film.html has the times).
  const PARTS = [0, 5, 9.5, 14.5, 18.5];
  for (const film of $$('.film')) {
    const video = $('video', film), hold = $('.hold', film), sound = $('.sound', film), says = $$('.say', film);
    let on = !still.matches, seen = false, heard = false;
    const run = () => {
      if (on && seen && !document.hidden) video.play().catch(() => {});
      else video.pause();
    };
    const words = () => { const n = PARTS.findLastIndex((t) => video.currentTime >= t - .04); says.forEach((s, i) => s.classList.toggle('on', i === n)); };
    const reel = {
      get playing() { return on; }, get loud() { return !video.muted; },
      play(v) { on = v; run(); },
      // The first time, the music starts at its beginning, and so does the film.
      listen(v) { video.muted = !v; if (v) { on = true; if (!heard) video.currentTime = 0; heard = true; } run(); },
    };
    const tick = () => { words(); if (!video.paused) requestAnimationFrame(tick); };
    video.addEventListener('play', tick); video.addEventListener('seeked', words);
    new IntersectionObserver(([e]) => { seen = e.isIntersecting; run(); }).observe(video);
    document.addEventListener('visibilitychange', run);
    const svg = (d) => `<svg viewBox="0 0 16 16" aria-hidden="true">${d}</svg>`;
    const mark = () => {
      const p = reel.playing, l = reel.loud;
      hold.setAttribute('aria-label', p ? 'Pause the film' : 'Play the film'); hold.classList.toggle('wide-hold', !p);
      hold.innerHTML = p ? svg('<path d="M5.5 3.5v9M10.5 3.5v9"/>') : svg('<path d="M5 3.5v9l7.5-4.5z"/>') + 'Play';
      sound.setAttribute('aria-label', l ? 'Turn the sound off' : 'Play with sound'); sound.classList.toggle('wide-hold', !l);
      sound.innerHTML = svg('<path d="M2.5 6.2v3.6h2.3L8 12.5v-9L4.8 6.2z"/>' + (l ? '<path d="M10.3 6a2.8 2.8 0 0 1 0 4M12.2 4.2a5.4 5.4 0 0 1 0 7.6"/>' : '<path d="M10.5 6.3l3.4 3.4M13.9 6.3l-3.4 3.4"/>')) + (l ? '' : 'Sound');
    };
    mark(); hold.addEventListener('click', () => { reel.play(!reel.playing); mark(); }); sound.addEventListener('click', () => { reel.listen(!reel.loud); mark(); });
  }

  for (const bar of $$('.reel-bar')) {
    const reel = document.getElementById(bar.dataset.for), items = [...reel.children], n = $('.count', bar), two = (v) => String(v).padStart(2, '0');
    const at = () => { const end = reel.scrollLeft + reel.clientWidth >= reel.scrollWidth - 4; if (end && reel.scrollLeft > 4) return items.length - 1; const x = reel.getBoundingClientRect().left + parseFloat(getComputedStyle(reel).paddingLeft); return items.reduce((b, e, i) => Math.abs(e.getBoundingClientRect().left - x) < Math.abs(items[b].getBoundingClientRect().left - x) ? i : b, 0); };
    const show = () => { n.textContent = `${two(at() + 1)} / ${two(items.length)}`; };
    const step = (d) => { const w = items[1].offsetLeft - items[0].offsetLeft; reel.scrollBy({ left: d * w, behavior: still.matches ? 'auto' : 'smooth' }); };
    $$('button', bar).forEach((b, i) => b.addEventListener('click', () => step(i ? 1 : -1)));
    reel.addEventListener('keydown', (e) => { if (e.target === reel && /^Arrow(Left|Right)$/.test(e.key)) { e.preventDefault(); step(e.key === 'ArrowRight' ? 1 : -1); } });
    reel.addEventListener('scroll', show, { passive: true }); show();
  }

  for (const tabs of $$('.tabs')) {
    const all = $$('button', tabs);
    all.forEach((b) => b.addEventListener('click', () => all.forEach((o) => { const on = o === b; o.setAttribute('aria-selected', on); document.getElementById(o.getAttribute('aria-controls')).hidden = !on; })));
    tabs.addEventListener('keydown', (e) => { const d = { ArrowDown: 1, ArrowUp: -1 }[e.key]; if (d) { e.preventDefault(); const n = all[(all.indexOf(document.activeElement) + d + all.length) % all.length]; n.focus(); n.click(); } });
  }

  for (const s of $$('.switch')) $$('button', s).forEach((b) => b.addEventListener('click', () => $$('button', s).forEach((o) => { o.setAttribute('aria-pressed', o === b); document.getElementById(o.dataset.side).hidden = o !== b; })));

  for (const f of $$('.find')) f.addEventListener('input', () => {
    const words = f.value.toLowerCase().split(/\s+/).filter(Boolean); let n = 0;
    for (const a of $$('.ask')) { const hit = words.every((w) => a.textContent.toLowerCase().includes(w)); a.hidden = !hit; n += hit; }
    for (const g of $$('.ask-group')) g.hidden = !$$('.ask', g).some((a) => !a.hidden);
    $('#none').hidden = n > 0;
  });

  // The section you're in, in the bar over a document.
  for (const toc of $$('.toc')) {
    const now = $('[data-now]', toc), heads = $$('.doc h2', toc.parentElement);
    const mark = () => { if (!toc.offsetHeight) return; let i = heads.findLastIndex((h) => h.getBoundingClientRect().top < 170); now.textContent = heads[Math.max(i, 0)].textContent; };
    addEventListener('scroll', mark, { passive: true }); mark();
    $$('a', toc).forEach((a) => a.addEventListener('click', () => { toc.open = false; }));
  }

  // The one-file preview holds every page; the hash says which one shows.
  const pages = $$('main[data-page]');
  if (pages.length > 1) {
    const go = () => {
      const id = decodeURIComponent(location.hash.slice(1)), target = id && document.getElementById(id);
      const page = pages.find((p) => p.dataset.page === id) || target?.closest?.('main[data-page]') || pages[0];
      pages.forEach((p) => { p.hidden = p !== page; });
      $$('[data-to]').forEach((a) => a.dataset.to === page.dataset.page ? a.setAttribute('aria-current', 'page') : a.removeAttribute('aria-current'));
      if (target && !target.matches('main')) target.scrollIntoView(); else scrollTo(0, 0);
      onScroll();
    };
    addEventListener('hashchange', go); go();
  }
})();
