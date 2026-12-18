import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'

const api = process.env.GX_API ?? 'http://127.0.0.1:8080'

export default defineConfig({
  plugins: [react(), tailwindcss()],
  // noVNC uses top-level await.
  build: { target: 'es2022', chunkSizeWarningLimit: 1500 },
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
