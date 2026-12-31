import { readFileSync } from 'node:fs'
import type { Page } from '@playwright/test'
import { expect, test } from './test'

// The map as a person sees it, in Chromium and Firefox: every word is inside
// its box, and nothing covers a box or a word. The server's part, where
// everything stands, has tests of its own (crates/sentinel-map). The three
// maps are made up, and in a file, so that they are the same every time.

interface Named {
  name: string
}
interface Made {
  id: number
  name: string
  devices?: Named[]
  sites: Named[]
}
const MAPS = JSON.parse(readFileSync(new URL('./maps.json', import.meta.url), 'utf8')) as Record<'campus' | 'organization' | 'hundred', Made>

/** Names that are hard to fit, for every third device and site. */
const HARD = ['WWWWWWWW-MMMMMMMM-01', 'a-very-long-name-of-a-switch-on-the-second-floor-of-building-12', '本社ネットワークスイッチ一号機', 'ÄÖÜ Straße Übergabepunkt', 'مبنى الإدارة الرئيسي', 'iiiiiiiiiiiiiiiiiiiiiiiiiiiii']

function renamed(map: Made): Made {
  const other = <T extends Named>(all: T[]) => all.map((x, i) => (i % 3 === 0 ? { ...x, name: HARD[(i / 3) % HARD.length] ?? x.name } : x))
  return { ...map, sites: other(map.sites), ...(map.devices && { devices: other(map.devices) }) }
}

/** What is wrong with the drawing in the page, in words. */
const faults = (page: Page) =>
  page.getByRole('group', { name: /^(Map|Sites) of / }).evaluate((svg) => {
    interface Area {
      what: string
      left: number
      right: number
      top: number
      bottom: number
    }
    const area = (el: Element, what: string): Area => {
      const { left, right, top, bottom } = el.getBoundingClientRect()
      return { what, left, right, top, bottom }
    }
    const meet = (a: Area, b: Area, by = 1) => Math.min(a.right, b.right) - Math.max(a.left, b.left) > by && Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > by
    const inside = (a: Area, b: Area, by = 1) => a.left >= b.left - by && a.right <= b.right + by && a.top >= b.top - by && a.bottom <= b.bottom + by
    const out: string[] = []
    const boxes: Area[] = []
    const sites: Area[] = []
    const words: (Area & { box: Area | null })[] = []
    for (const text of svg.querySelectorAll('text')) {
      if (!text.textContent) continue
      // Letters are lower than the line they stand on is high.
      const line = area(text, `"${text.textContent}"`)
      const high = line.bottom - line.top
      const letters = { ...line, top: line.top + high * 0.2, bottom: line.bottom - high * 0.2 }
      // What it is written in: the words of a line, or a box. The ring around
      // a chosen one is not meant.
      const own = text.closest('[role=button], [pointer-events=none]')
      const shape = [...(own && svg.contains(own) ? own.querySelectorAll('rect') : [])].find((r) => !r.classList.contains('fill-none') && !r.classList.contains('fill-transparent'))
      const box = shape ? area(shape, `the box of ${line.what}`) : null
      if (box && !inside(letters, box)) out.push(`${line.what} is not inside its box`)
      const same = box && boxes.find((b) => b.left === box.left && b.top === box.top)
      words.push({ ...letters, box: same ?? box })
      if (!box || same) continue
      boxes.push(box)
      if (shape?.getAttribute('rx') === '12') sites.push(box)
    }
    // From far away a site is one box, on top of those of its devices.
    const seen = boxes.filter((a) => !sites.some((b) => b !== a && inside(a, b, 0)))
    seen.forEach((a, i) => seen.slice(i + 1).forEach((b) => meet(a, b) && out.push(`${a.what} and ${b.what} overlap`)))
    const read = words.filter((w) => !w.box || seen.includes(w.box))
    read.forEach((a, i) => {
      read.slice(i + 1).forEach((b) => meet(a, b) && out.push(`${a.what} and ${b.what} overlap`))
      if (!a.box) seen.forEach((b) => meet(a, b) && out.push(`${a.what} is on ${b.what}`))
    })
    return { boxes: seen.length, words: read.length, out }
  })

for (const [which, shows] of [['campus', 'devices'], ['organization', 'sites'], ['hundred', 'sites']] as const) {
  for (const theme of ['dark', 'light'] as const) {
    test(`everything on the map can be read: ${which}, ${theme}`, async ({ browser, baseURL, storageState }) => {
      test.setTimeout(90_000)
      const map = renamed(MAPS[which])
      const { id, name } = map
      // As the browser's own zoom does it: larger pixels, and fewer of them.
      for (const zoom of [0.5, 0.75, 1, 1.25, 1.5, 2]) {
        const context = await browser.newContext({ baseURL, storageState, colorScheme: theme, deviceScaleFactor: zoom, viewport: { width: Math.round(1920 / zoom), height: Math.round(1080 / zoom) } })
        const page = await context.newPage()
        await page.addInitScript((shows) => localStorage.setItem('sentinel.network-map', JSON.stringify({ opens: shows })), shows)
        await page.route('**/api/v2/maps', (route) => route.fulfill({ json: [{ id, name, is_site: false, above: [], sites: map.sites.length, devices: 100, down: 0 }] }))
        await page.route(/\/api\/v2\/maps\/\d+(\/sites)?(\?|$)/, (route) => route.fulfill({ json: map }))
        await page.goto(`/map?folder=${id}`)
        await page.evaluate((theme) => document.documentElement.setAttribute('data-theme', theme), theme)
        const picture = page.getByRole('group', { name: `${shows === 'sites' ? 'Sites' : 'Map'} of ${name}` })
        await expect(picture.locator('text').filter({ hasText: /./ }).first()).toBeVisible()
        await page.evaluate(() => document.fonts.ready)
        const least = shows === 'sites' ? map.sites.length : 4
        // How much runs is written in the same places as how full it is.
        if (theme === 'dark') await page.getByRole('button', { name: 'Show traffic' }).click()
        // All of it, then closer and closer.
        for (const closer of [0, 1, 2, 3]) {
          if (closer) await page.getByRole('button', { name: 'Zoom in' }).click()
          const { out, boxes, words } = await faults(page)
          expect.soft(out, `browser at ${zoom * 100} %, ${closer} times closer`).toEqual([])
          expect(boxes).toBeGreaterThanOrEqual(least)
          expect(words).toBeGreaterThanOrEqual(boxes)
        }
        await context.close()
      }
    })
  }
}
