import { fileURLToPath } from 'node:url'
import { defineConfig } from 'vite'
import { sitePlugin } from './plugin'

// The public website, published with GitHub Pages: docs/dev/website.md.
export default defineConfig({
  root: fileURLToPath(new URL('.', import.meta.url)),
  // The folder the site is in. An own domain has none: SITE_BASE=/
  base: process.env.SITE_BASE || '/Sentinel/',
  publicDir: false,
  plugins: [sitePlugin(process.env.SITE_ORIGIN || 'https://stevy2191.github.io')],
  // The page's security policy has no data: scripts, fonts or styles.
  build: { outDir: '../dist-site', emptyOutDir: true, assetsInlineLimit: 0, rollupOptions: { input: ['index.html', 'wiki.html'].map((f) => fileURLToPath(new URL(f, import.meta.url))) } },
  preview: { port: 3198, strictPort: true, host: '127.0.0.1' },
})
