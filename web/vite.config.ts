import { writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { promisify } from 'node:util'
import { brotliCompress, gzip } from 'node:zlib'
import { defineConfig, type Plugin } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'

const api = process.env.GX_API ?? 'http://127.0.0.1:8080'

/** Writes a .br and a .gz copy of each file that gets smaller: what the server sends (crates/gx-server/src/web.rs). */
const compress: Plugin = {
  name: 'compress',
  apply: 'build',
  writeBundle: {
    order: 'post',
    async handler({ dir }, bundle) {
      const files = Object.values(bundle).filter((f) => /\.(js|css|html|ttf)$/.test(f.fileName))
      await Promise.all(
        files.map(async (f) => {
          const plain = Buffer.from(f.type === 'chunk' ? f.code : f.source)
          await writeFile(join(dir!, `${f.fileName}.br`), await promisify(brotliCompress)(plain))
          await writeFile(join(dir!, `${f.fileName}.gz`), await promisify(gzip)(plain, { level: 9 }))
        }),
      )
    },
  },
}

export default defineConfig({
  plugins: [react(), tailwindcss(), compress],
  build: {
    // noVNC uses top-level await.
    target: 'es2022',
    rolldownOptions: {
      output: {
        // Pages load on their own (src/page.ts). Left alone, what they have in common becomes
        // a hundred small files, and the first page needs fifty of them.
        codeSplitting: {
          groups: [
            { name: 'vendor', tags: ['$initial'], test: /node_modules/, priority: 3 },
            { name: 'app', tags: ['$initial'], priority: 2 },
            { name: 'shared', minShareCount: 2, test: /[\\/]src[\\/]|lucide/, priority: 1 },
          ],
        },
      },
    },
  },
  optimizeDeps: { esbuildOptions: { target: 'es2022' } },
  server: {
    proxy: {
      '/api': { target: api, ws: true, changeOrigin: false },
      '/hooks': { target: api },
      // Public artifact links; a plain '/s' would also catch /settings.
      '^/s/[A-Za-z0-9_-]{32}': { target: api },
    },
  },
})
