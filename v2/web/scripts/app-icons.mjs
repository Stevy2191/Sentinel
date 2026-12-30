// Draws the icons that phones put on their home screen from the logo's master
// drawing. Run it again after changing the logo:
//
//   node scripts/app-icons.mjs      (from v2/web; needs Playwright's Chromium)
//
// - app-icon-maskable.png: Android cuts it to its own shape. The logo stays
//   small enough for a circle, and the edge is one flat color, because
//   browsers add more of that color around it.
// - app-icon-512.png and -192.png: for whoever shows the picture as it is.
// - apple-touch-icon.png: iPhone and iPad, which round the corners themselves.
import { readFile, writeFile } from 'node:fs/promises'
import { chromium } from '@playwright/test'

const root = new URL('../', import.meta.url)
const master = await readFile(new URL('../docs/assets/sentinel-logo.svg', root), 'utf8')
const logo = `data:image/svg+xml;base64,${Buffer.from(master).toString('base64')}`

/** File, its size in pixels, and how much of its width the logo takes. */
const ICONS = [
  ['app-icon-maskable.png', 512, 0.64],
  ['app-icon-512.png', 512, 0.8],
  ['app-icon-192.png', 192, 0.8],
  ['apple-touch-icon.png', 180, 0.8],
]

const browser = await chromium.launch({ executablePath: process.env.SENTINEL_E2E_CHROMIUM || undefined })
const page = await browser.newPage()
for (const [name, size, part] of ICONS) {
  await page.setViewportSize({ width: size, height: size })
  await page.setContent(`<style>
    body { margin: 0; height: 100vh; display: grid; place-items: center;
      background: radial-gradient(circle at 50% 46%, #6b2a12, #2b1a1c 36%, #171b24 62%) #171b24 }
    img { width: ${part * 100}vw; height: ${part * 100}vw }
  </style><img src="${logo}">`)
  await page.locator('img').evaluate((img) => img.decode())
  const bytes = await page.screenshot()
  await writeFile(new URL(`public/${name}`, root), bytes)
  console.log(`${name} ${Math.round(bytes.length / 1024)} KB`)
}
await browser.close()
