import { defineConfig } from 'vitest/config'
import react from '@vitejs/plugin-react'
import { helpPlugin } from './build/help-plugin'

// `npm run dev` talks to a Sentinel server on this machine (see
// v2/docs/dev/web.md). changeOrigin stays off: the server compares Origin
// with Host on every change (CSRF defense).
const server = process.env.SENTINEL_DEV_SERVER ?? 'http://127.0.0.1:3101'

export default defineConfig({
  plugins: [react(), helpPlugin()],
  // Never inline files as data: URLs: the server's CSP blocks inlined fonts.
  build: { assetsInlineLimit: 0 },
  server: { proxy: { '/api': { target: server, changeOrigin: false } } },
  test: { include: ['src/**/*.test.ts', 'build/**/*.test.ts', 'site/**/*.test.ts'] },
})
