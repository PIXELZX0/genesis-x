// Builds the app's translation tables: the web panel's strings (web/src/i18n/*.ts)
// plus the app's own (ios/strings/*.json), written to GXKit's resources.
// Run from the repository root after changing either: node ios/scripts/gen-strings.mjs
// It needs Node 23.6 or later, which imports TypeScript files directly.
// With --check it writes nothing and fails when the tables are out of date (for CI).
import { readFileSync, writeFileSync, mkdirSync, existsSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'

const check = process.argv.includes('--check')
let stale = false
const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..')

async function load(lang) {
  const mod = await import(pathToFileURL(join(root, 'web', 'src', 'i18n', `${lang}.ts`)).href)
  return mod[lang]
}

const out = join(root, 'ios', 'GXKit', 'Sources', 'GXKit', 'Resources', 'strings')
mkdirSync(out, { recursive: true })
const en = { ...(await load('en')), ...JSON.parse(readFileSync(join(root, 'ios', 'strings', 'en.json'), 'utf8')) }
for (const lang of ['en', 'ko']) {
  const dict = lang === 'en' ? en : { ...(await load('ko')), ...JSON.parse(readFileSync(join(root, 'ios', 'strings', 'ko.json'), 'utf8')) }
  const missing = Object.keys(en).filter((k) => !(k in dict))
  if (missing.length) console.warn(`${lang}: ${missing.length} keys fall back to English: ${missing.slice(0, 10).join(', ')}`)
  const sorted = Object.fromEntries(Object.keys(dict).sort().map((k) => [k, dict[k]]))
  const file = join(out, `${lang}.json`)
  const text = JSON.stringify(sorted, null, 1) + '\n'
  if (check) {
    if (!existsSync(file) || readFileSync(file, 'utf8') !== text) {
      console.error(`${lang}: out of date; run node ios/scripts/gen-strings.mjs`)
      stale = true
    }
  } else {
    writeFileSync(file, text)
  }
  console.log(`${lang}: ${Object.keys(sorted).length} strings`)
}
if (stale) process.exit(1)
