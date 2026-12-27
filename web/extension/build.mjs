// Builds the extension for both browsers: node extension/build.mjs [--zip], in web/.
// extension/dist/chrome and extension/dist/firefox can be loaded as they are.
import { execFileSync } from 'node:child_process'
import { cpSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { build } from 'vite'

const root = dirname(fileURLToPath(import.meta.url))
const dist = join(root, 'dist')
const { version } = JSON.parse(readFileSync(join(root, '..', 'package.json'), 'utf8'))
rmSync(dist, { recursive: true, force: true })

const common = { root, configFile: false, logLevel: 'warn', base: './', publicDir: false }
// The background is one plain script, which both browsers take.
await Promise.all([
  build({ ...common, plugins: [react(), tailwindcss()], build: { outDir: 'dist/pages', target: 'es2022', chunkSizeWarningLimit: 4000, rolldownOptions: { input: [join(root, 'panel.html'), join(root, 'ask.html')] } } }),
  build({ ...common, build: { outDir: 'dist/background', target: 'es2022', rolldownOptions: { input: join(root, 'src/background.ts'), output: { format: 'iife', entryFileNames: 'background.js' } } } }),
])

const icons = Object.fromEntries([16, 32, 48, 128].map((n) => [n, `icons/${n}.png`]))
const shared = {
  name: 'Genesis X',
  description: '__MSG_description__',
  default_locale: 'en',
  version: version.replace(/-.*/, ''),
  icons,
}
const permissions = ['storage', 'tabs', 'activeTab', 'scripting', 'contextMenus', 'alarms']
const button = { default_title: 'Genesis X', default_icon: icons }
const manifests = {
  chrome: {
    manifest_version: 3,
    ...shared,
    minimum_chrome_version: '116',
    permissions: [...permissions, 'sidePanel'],
    optional_host_permissions: ['<all_urls>'],
    background: { service_worker: 'background.js' },
    action: button,
    side_panel: { default_path: 'panel.html' },
  },
  // Version 2: only there does Firefox keep the background page, and with it the connection, open.
  firefox: {
    manifest_version: 2,
    ...shared,
    permissions,
    optional_permissions: ['<all_urls>'],
    background: { scripts: ['background.js'], persistent: true },
    browser_action: button,
    sidebar_action: { default_title: 'Genesis X', default_panel: 'panel.html', default_icon: icons, open_at_install: false },
    browser_specific_settings: {
      gecko: {
        id: 'extension@genesis-x.pixelzx.com',
        strict_min_version: '128.0',
        // What goes to the person's own Genesis X server.
        data_collection_permissions: { required: ['authenticationInfo', 'personalCommunications', 'websiteContent', 'browsingActivity'] },
      },
    },
  },
}
for (const [browser, manifest] of Object.entries(manifests)) {
  const out = join(dist, browser)
  mkdirSync(out)
  for (const from of ['dist/pages', 'dist/background', 'static']) cpSync(join(root, from), out, { recursive: true })
  for (const file of ['LICENSE', 'NOTICE.md']) cpSync(join(root, '../..', file), join(out, file))
  writeFileSync(join(out, 'manifest.json'), `${JSON.stringify(manifest, null, 2)}\n`)
  if (process.argv.includes('--zip')) execFileSync('zip', ['-qr', '-X', join(dist, `genesis-x-${browser}-${version}.zip`), '.'], { cwd: out })
}
for (const d of ['pages', 'background']) rmSync(join(dist, d), { recursive: true })
