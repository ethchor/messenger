// Builds the site into dist/: one HTML file per page, no dependencies.
//   node site/build.mjs            the site
//   node site/build.mjs --preview  also dist/preview.html, every page in
//                                  one file
import { readFileSync as read, writeFileSync as write, mkdirSync, cpSync, readdirSync, rmSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url)), repo = join(here, '..'), dist = join(here, 'dist');
const preview = process.argv.includes('--preview');
const site = {
  name: 'Vimu Kale', contact: 'ethchor@gmail.com', days: '30',
  // As the live server's settings have it (MESSENGER_HOSTING in infra/.env).
  hosting: 'The message server runs on a computer we rent from Google Cloud in the USA, and the call server on one in India. Cloudflare carries the traffic between your device and these servers, and stores the encrypted files and backups. These companies see internet addresses and encrypted data. They can’t open what’s encrypted.',
  app: 'https://qchat.qwantarc.com', code: 'https://github.com/ethchor/messenger',
};
const svg = (d, v = 16) => `<svg viewBox="0 0 ${v} ${v}" aria-hidden="true">${d}</svg>`;
const icon = {
  arrow: svg('<path d="M2.5 8h11M9.5 4l4 4-4 4"/>'), back: svg('<path d="M13.5 8h-11M6.5 4l-4 4 4 4"/>'), down: svg('<path d="M3.5 6l4.5 4.5L12.5 6"/>'), out: svg('<path d="M4.5 11.5l7-7M6 4.5h5.5V10"/>'), menu: svg('<path d="M2.5 4h11M2.5 8h11M2.5 12h7"/>'),
};
const Q = '<svg viewBox="0 0 100 100" fill="none" stroke-linecap="round" aria-hidden="true"><circle class="ring" cx="48.53" cy="48.53" r="38.04" stroke-width="12.99"/><line class="tail" x1="64.31" y1="64.31" x2="88.65" y2="88.65" stroke-width="14.7"/></svg>';
const credits = JSON.parse(read(join(here, 'credits.json'), 'utf8'));

// What pages can say: {{pic tall moon}}, {{proof …}}, {{icon arrow}}.
const fill = (t) => t
  .replace(/\{\{pic (\w+) (\w+) "([^"]*)"\}\}/g, (_, shape, art, alt) => `<div class="pic ${shape}"><canvas data-art="${art}" role="img" aria-label="${alt}"></canvas></div>`)
  .replace(/\{\{proof "([^"]*)" "([^"]*)" (\S+) "([^"]*)"\}\}/g, (_, a, b, href, label) => `<details class="proof"><summary aria-label="What this rests on"></summary><div class="card-pop"><b>What this rests on</b><p>${a}</p><b>Where it ends</b><p>${b}</p><a href="${href}">${label}</a></div></details>`)
  .replace(/\{\{icon (\w+)\}\}/g, (_, n) => icon[n])
  .replace(/\{\{avatar (\w+)( \w+)?( #\w+)?\}\}/g, (_, n, c, bg) => `<img class="face${c ?? ''}" style="background:${(bg ?? ' #2a2a2f').trim()}" src="assets/avatars/${n}.svg" alt="">`)
  .replace(/\{\{credits\}\}/g, credits.map((c) => `<li><div class="row"><b>${c.title}</b><p>${c.what} ${c.when}. ${c.use}</p><a class="go" href="${c.url ?? `https://wellcomecollection.org/works/${c.id}`}">${c.from ?? 'Wellcome Collection'} ${icon.out}</a></div></li>`).join(''))
  .replace(/\{\{(contact|name|days|hosting|app|code)\}\}/g, (_, k) => site[k]);

const menus = [
  ['Features', [['features', 'Everything it does'], ['features#talk', 'Messages and calls'], ['features#together', 'Groups'], ['features#quiet', 'Vanish mode and locks']]],
  ['Security', [['security', 'How it’s sealed'], ['security#sees', 'What our server sees'], ['security#limits', 'What we can’t promise'], ['security#holes', 'Report a hole']]],
  ['Community', [['community', 'Take part'], ['news', 'What’s new'], ['community#rules', 'House rules']]],
  ['Support', [['support', 'Questions and answers'], ['contact', 'Contact us'], ['delete-account', 'Delete your account']]],
  ['About', [['design', 'Design language'], ['credits', 'Picture credits']]],
  ['Terms and policies', [['legal', 'All documents'], ['privacy', 'Privacy policy'], ['terms', 'Terms of use']]],
];
const link = (to) => { const [p, f] = to.split('#'); return `${p}.html${f ? '#' + f : ''}`; };
const items = (list) => list.map(([to, t]) => `<li><a href="${link(to)}">${t}</a></li>`).join('');
const pill = (to, t) => `<a class="pill" data-to="${to}" href="${link(to)}">${t}</a>`;
const drop = (t, list, end = '') => `<details class="drop ${end}"><summary class="pill">${t} ${icon.down}</summary><div class="card-pop">${list.map(([to, n]) => `<a href="${link(to)}">${n}</a>`).join('')}</div></details>`;
const top = `<a class="skip" href="#content">Skip to the content</a>
<header class="top wrap"><a class="name" href="index.html" aria-label="Qchat, home">${Q}<span>chat</span></a>
<nav class="wide left" aria-label="Main">${drop('Features', menus[0][1])}${drop('Security', menus[1][1])}${pill('news', 'News')}</nav>
<nav aria-label="More"><span class="wide" style="gap:8px">${drop('Community', menus[2][1], 'end')}${drop('Support', menus[3][1], 'end')}</span>${pill('download', 'Get Qchat')}<button class="box" id="more" aria-label="All pages" aria-expanded="false">${icon.menu}</button></nav></header>
<div class="sheet" hidden>${menus.map(([t, l], i) => `<details${i ? '' : ' open'}><summary>${t}</summary><ul>${items(l)}</ul></details>`).join('')}</div>`;
const end = `<footer class="site-end dark"><div><a class="name" href="index.html" aria-label="Qchat, home">${Q}<span>chat</span></a></div>
<div class="list">${menus.map(([t, l]) => `<details><summary>${t}</summary><ul>${items(l)}</ul></details>`).join('')}<p class="aim"><b>What we’re for</b>A messenger for the people you’d trust with your house keys. It’s free, it has no ads, and it’s run by one person who answers the mail.</p></div>
<div class="last"><span>Qchat is run by ${site.name}</span><span>${site.contact}</span></div></footer>`;

// The legal texts are the server's own, so there is only one of each.
function legal(name) {
  let t = read(join(repo, 'crates/server/src/pages', `${name}.html`), 'utf8').replace(/<!--\/?email_off-->/g, '').replace(/<\/?section>\n?/g, '');
  const title = t.match(/<h1>(.*?)<\/h1>/)[1], since = t.match(/In force since ([^.]+)\./)?.[1];
  t = t.replace(/<h1>.*?<\/h1>\n/, '').replace(/<p class="small">.*?<\/p>\n/, '').replace(/<script.*?<\/script>/, '');
  if (name === 'delete-account') t = t.replace(/<p>Type your username and your recovery key[\s\S]*?<\/noscript>/, `<p>You can do it on our server’s page, with your username and your recovery key: the 64 letters and digits you saved when you signed up. The key doesn’t leave that page.</p><p><a href="${site.app}/delete-account">Delete your account at qchat.qwantarc.com</a></p>`);
  let n = 0; const heads = [];
  t = t.replace(/<h2>(.*?)<\/h2>/g, (_, h) => { heads.push(h); return `<h2 id="${name}-${++n}">${h}</h2>`; }).replace(/href="\/(privacy|terms|delete-account)"/g, 'href="$1.html"');
  const kind = { privacy: 'Policy', terms: 'Agreement', 'delete-account': 'Guide' }[name];
  return `---\ntitle: ${title}\nabout: ${title} of Qchat.\n---\n<details class="toc"><summary class="wrap"><span data-now>${heads[0]}</span></summary><ol class="wrap">${heads.map((h, i) => `<li><a href="#${name}-${i + 1}">${h}</a></li>`).join('')}</ol></details>
<div class="wrap"><div class="doc-top"><a class="go soft" href="legal.html">{{icon back}} All documents</a><h1>${title}</h1></div>
<dl class="facts">${since ? `<div><dt>In force since</dt><dd>${since}</dd></div>` : ''}<div><dt>Type</dt><dd>${kind}</dd></div><div><dt>For</dt><dd>Everyone on Qchat</dd></div><div><dt>Questions</dt><dd><a href="mailto:{{contact}}">{{contact}}</a></dd></div></dl>
<article class="doc">${t}</article></div>`;
}

const order = ['index', 'features', 'security', 'download', 'community', 'news', 'support', 'contact', 'legal', 'privacy', 'terms', 'delete-account', 'design', 'credits'];
const pages = order.map((name) => {
  const raw = ['privacy', 'terms', 'delete-account'].includes(name) ? legal(name) : read(join(here, 'pages', `${name}.html`), 'utf8');
  const [, head, body] = raw.match(/^---\n([\s\S]*?)\n---\n([\s\S]*)$/);
  const meta = Object.fromEntries(head.split('\n').map((l) => [l.slice(0, l.indexOf(':')), l.slice(l.indexOf(':') + 2)]));
  return { name, ...meta, body: fill(body) };
});
const names = new Set(order);

const head = (title, about, css) => `<!doctype html>\n<html lang="en">\n<head>\n<meta charset="utf-8">\n<title>${title}</title>\n<meta name="claude:search" content="The website of Qchat, an end-to-end encrypted messenger: landing page, features, security, download, community, support and legal pages, with collages made from old engravings.">\n<meta name="viewport" content="width=device-width, initial-scale=1">\n<meta name="description" content="${about}">\n<link rel="icon" href="assets/icon.svg" type="image/svg+xml">\n${css}\n</head>\n<body>\n`;

rmSync(dist, { recursive: true, force: true });
mkdirSync(join(dist, 'assets'), { recursive: true });
cpSync(join(here, 'assets'), join(dist, 'assets'), { recursive: true });
cpSync(join(repo, 'design/avatars'), join(dist, 'assets/avatars'), { recursive: true, filter: (f) => !f.endsWith('.txt') });
cpSync(join(repo, 'crates/server/src/pages/icon.svg'), join(dist, 'assets/icon.svg'));
for (const p of pages) {
  const here_ = (t) => t.replaceAll(`data-to="${p.name}"`, `data-to="${p.name}" aria-current="page"`);
  const html = `${head(p.name === 'index' ? 'Qchat: a messenger that keeps its mouth shut' : `${p.title} · Qchat`, p.about, '<link rel="stylesheet" href="assets/site.css">')}${here_(top)}\n<main id="content" data-page="${p.name}">\n${p.body}\n</main>\n${end}\n<script src="assets/art.js"></script>\n<script src="assets/site.js"></script>\n</body>\n</html>\n`;
  for (const [, to, f] of html.matchAll(/href="([\w-]+)\.html(?:#([\w-]+))?"/g)) {
    if (!names.has(to)) throw Error(`${p.name} links to ${to}, which isn't there`);
    if (f && !pages.find((q) => q.name === to).body.includes(`id="${f}"`)) throw Error(`${p.name} links to ${to}#${f}, which isn't there`);
  }
  if (html.includes('{{')) throw Error(`${p.name}: ${html.match(/\{\{.{0,60}/)[0]}`);
  write(join(dist, `${p.name}.html`), html);
}

if (preview) {
  const data = (f, type) => `data:${type};base64,${read(f).toString('base64')}`;
  const scans = Object.fromEntries(readdirSync(join(here, 'assets/archive')).filter((f) => !f.startsWith('spell-')).map((f) => [f.replace('.jpg', ''), data(join(here, 'assets/archive', f), 'image/jpeg')]));
  const one = (t) => t.replace(/href="([\w-]+)\.html(?:#([\w-]+))?"/g, (_, p, f) => `href="#${f ?? p}"`).replace('href="#content"', 'href="#index"')
    .replace(/src="assets\/avatars\/(\w+)\.svg"/g, (_, n) => `src="${data(join(repo, 'design/avatars', `${n}.svg`), 'image/svg+xml')}"`)
    .replace('src="assets/film.mp4"', () => `src="${data(join(here, 'assets/film.mp4'), 'video/mp4')}"`).replace('poster="assets/film.jpg"', () => `poster="${data(join(here, 'assets/film.jpg'), 'image/jpeg')}"`);
  const css = `<style>${read(join(here, 'assets/site.css'), 'utf8').replace(/url\(fonts\/([\w-]+\.woff2)\)/g, (_, f) => `url(${data(join(here, 'assets/fonts', f), 'font/woff2')})`)}</style>`;
  write(join(dist, 'preview.html'), one(`${head('Qchat website', pages[0].about, css).replace('assets/icon.svg', data(join(dist, 'assets/icon.svg'), 'image/svg+xml'))}${top}\n${pages.map((p, i) => `<main id="${p.name}" data-page="${p.name}"${i ? ' hidden' : ''}>\n${p.body}\n</main>`).join('\n')}\n${end}`) + `\n<script>window.QCHAT_SCANS=${JSON.stringify(scans)}</script>\n<script>${read(join(here, 'assets/art.js'), 'utf8')}</script>\n<script>${read(join(here, 'assets/site.js'), 'utf8')}</script>\n</body>\n</html>\n`);
}
console.log(`${pages.length} pages in ${dist}`);
