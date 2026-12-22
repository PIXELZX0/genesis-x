// Builds the public page into site/dist: index.html (Korean) and en/index.html (English).
// Pictures come from design/ and fonts from npm, so neither is copied into this folder.
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const site = dirname(fileURLToPath(import.meta.url));
const design = join(site, '..', 'design');
const dist = join(site, 'dist');
const read = (file) => readFileSync(join(site, file), 'utf8');
const copy = (from, to) => {
  mkdirSync(dirname(join(dist, to)), { recursive: true });
  cpSync(from, join(dist, to), { recursive: true });
};

// Where the page is served, with no slash at the end. The Pages workflow sets it.
const url = (process.env.SITE_URL || 'https://pixelzx0.github.io/genesis-x').replace(/\/+$/, '');

rmSync(dist, { recursive: true, force: true });
mkdirSync(dist, { recursive: true });

const template = read('template.html');
const languages = {
  ko: { file: 'index.html', root: '', self: `${url}/`, other: 'en/' },
  en: { file: 'en/index.html', root: '../', self: `${url}/en/`, other: '../' },
};
const keys = {};
const pictures = new Set();
for (const [lang, page] of Object.entries(languages)) {
  const strings = JSON.parse(read(`strings/${lang}.json`));
  const values = { ...strings, lang, url, root: page.root, self: page.self, other: page.other };
  const used = new Set();
  const html = template.replace(/\{\{([\w.]+)\}\}/g, (_, key) => {
    if (!(key in values)) throw new Error(`strings/${lang}.json has no "${key}"`);
    used.add(key);
    return values[key];
  });
  const unused = Object.keys(strings).filter((key) => !used.has(key));
  if (unused.length) throw new Error(`strings/${lang}.json has unused keys: ${unused.join(', ')}`);
  keys[lang] = used;
  for (const [, picture] of html.matchAll(/(?:src|href)="(?:\.\.\/)?design\/([^"]+)"/g)) pictures.add(picture);
  mkdirSync(dirname(join(dist, page.file)), { recursive: true });
  writeFileSync(join(dist, page.file), html);
}

for (const picture of pictures) {
  if (!existsSync(join(design, picture))) throw new Error(`design/${picture} does not exist`);
  copy(join(design, picture), `design/${picture}`);
}
copy(join(site, 'style.css'), 'style.css');
copy(join(site, 'og.png'), 'og.png');

const modules = join(site, 'node_modules');
for (const font of ['geist', 'geist-mono']) {
  const file = `${font}-latin-wght-normal.woff2`;
  copy(join(modules, '@fontsource-variable', font, 'files', file), `fonts/${file}`);
  copy(join(modules, '@fontsource-variable', font, 'LICENSE'), `fonts/${font}-LICENSE.txt`);
}
// Korean, in 92 small files: a browser fetches only those with letters the page uses.
const pretendard = join(modules, 'pretendard/dist/web/variable');
copy(join(pretendard, 'pretendardvariable-dynamic-subset.css'), 'fonts/pretendard.css');
copy(join(pretendard, 'woff2-dynamic-subset'), 'fonts/woff2-dynamic-subset');

console.log(`Built ${Object.values(languages).map((p) => p.file).join(', ')} with ${pictures.size} pictures into ${basename(dist)}/ for ${url}`);
