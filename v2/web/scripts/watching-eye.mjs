// Draws the three pictures of the living eye on the sign-in page from the
// logo's master drawing. Run it again after changing the logo:
//
//   node scripts/watching-eye.mjs      (from v2/web; needs Playwright's Chromium)
//
// - eye-tower.webp: the tower without the eye
// - eye-fire.webp:  the fire, FRAMES pictures under each other that loop
// - eye-iris.webp:  the iris and pupil, which move on their own
//
// With --site it draws the larger fire and iris of the public website into
// site/img instead (docs/dev/website.md).
//
// The boxes below are in the drawing's units (512 x 512); WatchingEye's
// styles in src/auth/watching-eye.css use the same numbers.
import { readFile, writeFile } from 'node:fs/promises'
import { chromium } from '@playwright/test'

const SITE = process.argv.includes('--site')
const FRAMES = SITE ? 20 : 30
// The website's fire is wider, so that no flame is cut off, and has no halo.
const FIRE = SITE ? { x: 40, y: 40, w: 432, h: 272 } : { x: 72, y: 40, w: 368, h: 272 }
const SCALE = SITE ? 3 : 1
const IRIS = { x: 192, y: 136, w: 128, h: 128 }

const root = new URL('../', import.meta.url)
const master = await readFile(new URL('../docs/assets/sentinel-logo.svg', root), 'utf8')
const browser = await chromium.launch({ executablePath: process.env.SENTINEL_E2E_CHROMIUM || undefined })
const page = await browser.newPage()
const pictures = await page.evaluate(draw, { master, FRAMES, FIRE, IRIS, SITE, SCALE })
await browser.close()
for (const [name, url] of Object.entries(pictures)) {
  if (SITE && name === 'eye-tower') continue
  const bytes = Buffer.from(url.split(',')[1], 'base64')
  await writeFile(new URL(SITE ? `site/img/${name.slice(4)}.webp` : `public/${name}.webp`, root), bytes)
  console.log(`${name}.webp ${Math.round(bytes.length / 1024)} KB`)
}

/** Runs in the browser. */
async function draw({ master, FRAMES, FIRE, IRIS, SITE, SCALE }) {
  /** The drawing with some parts taken out, `scale` pixels per unit. */
  async function render(change, box, scale) {
    const doc = new DOMParser().parseFromString(master, 'image/svg+xml')
    const eye = doc.querySelector('g[transform^="translate(256 200)"]')
    const [halo, fire, ...rest] = eye.children
    change({ svg: doc.documentElement, eye, halo, fire, rest })
    doc.documentElement.setAttribute('viewBox', `${box.x} ${box.y} ${box.w} ${box.h}`)
    doc.documentElement.setAttribute('width', box.w * scale)
    doc.documentElement.setAttribute('height', box.h * scale)
    const image = new Image()
    image.src = URL.createObjectURL(new Blob([new XMLSerializer().serializeToString(doc)], { type: 'image/svg+xml' }))
    await image.decode()
    const canvas = Object.assign(document.createElement('canvas'), { width: box.w * scale, height: box.h * scale })
    canvas.getContext('2d', { willReadFrequently: true }).drawImage(image, 0, 0)
    return canvas
  }
  const only = (keep) => (parts) => {
    for (const child of [...parts.svg.children]) if (child !== parts.eye && child.tagName !== 'defs') child.remove()
    const kept = keep(parts)
    for (const child of [...parts.eye.children]) if (!kept.includes(child)) child.remove()
  }

  const tower = await render(({ eye }) => eye.remove(), { x: 0, y: 0, w: 512, h: 512 }, 0.5)
  // The embers are the last circles; the page has its own, which rise.
  const iris = await render(only(({ rest }) => rest.slice(0, -14)), IRIS, SCALE)
  const halo = await render(only((p) => [p.halo]), FIRE, 0.5)
  const still = await render(only((p) => (p.fire.removeAttribute('filter'), [p.fire])), FIRE, 2)

  // Smooth noise that repeats every `py` cells in y and every `pz` in z.
  const hash = (x, y, z) => {
    let h = Math.imul(x, 374761393) ^ Math.imul(y, 668265263) ^ Math.imul(z, 1274126177)
    h = Math.imul(h ^ (h >>> 13), 1103515245)
    return ((h ^ (h >>> 16)) >>> 0) / 2 ** 31 - 1
  }
  const ease = (t) => t * t * (3 - 2 * t)
  const mix = (a, b, t) => a + (b - a) * t
  const mod = (a, n) => ((a % n) + n) % n
  function noise(x, y, z, py, pz, seed) {
    const [ix, iy, iz] = [Math.floor(x), Math.floor(y), Math.floor(z)]
    const [u, v, w] = [ease(x - ix), ease(y - iy), ease(z - iz)]
    const at = (a, b, c) => hash(ix + a + seed * 97, mod(iy + b, py), mod(iz + c, pz))
    const plane = (c) => mix(mix(at(0, 0, c), at(1, 0, c), u), mix(at(0, 1, c), at(1, 1, c), u), v)
    return mix(plane(0), plane(1), w)
  }

  const source = still.getContext('2d').getImageData(0, 0, still.width, still.height)
  const [cx, cy] = [(256 - FIRE.x) * 2, (200 - FIRE.y) * 2]
  const [width, height] = [(FIRE.w * SCALE) / 2, (FIRE.h * SCALE) / 2]
  const strip = Object.assign(document.createElement('canvas'), { width, height: height * FRAMES })
  const out = strip.getContext('2d')
  out.imageSmoothingQuality = 'high'
  const big = new OffscreenCanvas(still.width, still.height)
  for (let frame = 0; frame < FRAMES; frame++) {
    const t = frame / FRAMES
    const moved = new ImageData(still.width, still.height)
    for (let y = 0; y < still.height; y++)
      for (let x = 0; x < still.width; x++) {
        const [dx, dy] = [(x - cx) / 2, (y - cy) / 2]
        // 0 in the eye's middle, 1 at the tips: the fire is fixed at its root.
        const far = Math.min(1.3, Math.hypot(dx / 135, dy / 85))
        const [nx, ny] = [dx / 34, dy / 28]
        // The noise rises through the drawing, and that is what licks.
        const sway = noise(nx, ny + t * 6, t * 3, 6, 3, 1) + 0.5 * noise(nx * 2, ny * 2 + t * 12, t * 3, 12, 3, 2)
        const lift = noise(nx, ny + t * 6, t * 3, 6, 3, 3) + 0.5 * noise(nx * 2, ny * 2 + t * 12, t * 3, 12, 3, 4)
        // Whole stretches of the fire flare up and die down.
        const flare = 1 - 0.2 * far * noise(dx / 45 + 9, dy / 60 + 9, t * 4, 64, 4, 5)
        const sx = Math.round(cx + (dx * flare + sway * 10 * far) * 2)
        const sy = Math.round(cy + (dy * flare + lift * 12 * far + 3 * far) * 2)
        if (sx < 0 || sy < 0 || sx >= still.width || sy >= still.height) continue
        const [from, to] = [(sy * still.width + sx) * 4, (y * still.width + x) * 4]
        for (let c = 0; c < 4; c++) moved.data[to + c] = source.data[from + c]
      }
    big.getContext('2d').putImageData(moved, 0, 0)
    out.globalAlpha = 0.85 + 0.15 * noise(0, 0, t * 5, 64, 5, 6)
    if (!SITE) out.drawImage(halo, 0, frame * height)
    out.globalAlpha = 1
    out.drawImage(big, 0, frame * height, width, height)
    // A hot, soft middle: it shows when the iris looks aside or shuts.
    const [mx, my] = [(cx * SCALE) / 4, frame * height + (cy * SCALE) / 4]
    const core = out.createRadialGradient(mx, my, 0, mx, my, 27 * SCALE)
    core.addColorStop(0, 'rgb(255 244 180)')
    core.addColorStop(0.45, 'rgb(254 214 92 / 0.9)')
    core.addColorStop(1, 'rgb(251 170 36 / 0)')
    out.fillStyle = core
    out.fillRect(mx - 27 * SCALE, my - 27 * SCALE, 54 * SCALE, 54 * SCALE)
  }
  return {
    'eye-tower': tower.toDataURL('image/webp', 0.9),
    'eye-fire': strip.toDataURL('image/webp', 0.6),
    'eye-iris': iris.toDataURL('image/webp', 0.92),
  }
}
