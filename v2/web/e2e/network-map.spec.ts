import type { Locator } from '@playwright/test'
import { expect, test } from './test'

/** Where it is, to the pixel. */
async function place(what: Locator) {
  const at = await what.boundingBox()
  if (!at) throw new Error('not on the page')
  return { x: Math.round(at.x), y: Math.round(at.y), width: Math.round(at.width), height: Math.round(at.height) }
}

/** Where it is once the map no longer moves. It counts pictures and not time: on a
 * busy computer the next one may take longer than any wait. */
async function settled(what: Locator) {
  await what.evaluate(
    (el) =>
      new Promise<void>((done) => {
        let [last, same] = ['', 0]
        const look = () => {
          const { x, y, width } = el.getBoundingClientRect()
          const now = `${x} ${y} ${width}`
          same = now === last ? same + 1 : 0
          last = now
          if (same >= 5) done()
          else requestAnimationFrame(look)
        }
        requestAnimationFrame(look)
      }),
  )
  return place(what)
}

test('the map shows the network, and what is behind a click', async ({ page }) => {
  await page.goto('/map')
  await expect(page.getByRole('heading', { name: 'Network map' })).toBeVisible()
  const map = page.getByRole('group', { name: 'Map of All hosts' })
  // One is down, and what is behind it is cut off.
  await expect(map.getByRole('button', { name: /^annex-dist-01, Down/ })).toBeVisible()
  await expect(map.getByRole('button', { name: /^annex-acc-01, Unreachable/ })).toBeVisible()
  await expect(map.getByRole('button', { name: 'Link core-sw-01 to core-sw-02, 62% · 2×10G' })).toBeAttached()
  await expect(map.getByRole('button', { name: 'Link core-sw-01 to annex-dist-01, down' })).toBeAttached()

  await map.getByRole('button', { name: /^core-sw-01,/ }).click()
  const card = page.getByRole('region', { name: 'core-sw-01' })
  await expect(card).toContainText('0/1 to fw-hq-01 lan1')
  await expect(card).toContainText('0/25 to core-sw-02 0/25')
  await expect(card).toContainText('2 network devices')
  await expect(card.getByRole('link', { name: 'Host page' })).toHaveAttribute('href', /\/hosts\/\d+$/)

  await map.getByRole('button', { name: /^Link core-sw-01 to core-sw-02/ }).press('Enter')
  const link = page.getByRole('region', { name: 'core-sw-01 to core-sw-02' })
  await expect(link).toContainText('2 cables')
  await expect(link).toContainText('Both ends (LLDP, CDP)')
  await link.getByRole('button', { name: 'Close' }).click()
  await expect(link).toBeHidden()

  // The list of what is down leads there.
  await page.getByRole('button', { name: '2 down' }).click()
  await page.getByRole('list', { name: 'Down' }).getByRole('button', { name: 'annex-dist-01' }).click()
  await expect(page.getByRole('region', { name: 'annex-dist-01' })).toContainText('Problem')
})

test('the map is searched, zoomed and moved', async ({ page }) => {
  await page.goto('/map')
  const map = page.getByRole('group', { name: 'Map of All hosts' })
  const core = map.getByRole('button', { name: /^core-sw-01,/ })
  await expect(core).toBeVisible()
  const search = page.getByRole('combobox', { name: 'Go to a site or device' })
  const list = page.getByRole('listbox', { name: 'Sites and devices' })
  await search.fill('nowhere')
  await expect(list).toHaveText('Nothing found')
  await search.fill('10.20.40.')
  await expect(page.getByText('2 found')).toBeVisible()
  await expect(list.getByRole('option')).toHaveCount(2)
  await search.press('Enter')
  await expect(page.getByRole('region', { name: 'annex-acc-01' })).toBeVisible()
  await expect(list).toBeHidden()
  await page.getByRole('button', { name: 'Close' }).click()

  await page.getByRole('button', { name: 'Fit' }).click()
  const before = await settled(core)
  await page.getByRole('button', { name: 'Zoom in' }).click()
  await expect.poll(async () => (await core.boundingBox())?.width).toBeGreaterThan(before.width * 1.2)
  await page.getByRole('button', { name: 'Fit' }).click()
  await expect.poll(() => place(core)).toEqual(before)
  // The wheel needs no key, and what is under the pointer stays there.
  await core.hover()
  await page.mouse.wheel(0, -120)
  await expect.poll(async () => (await core.boundingBox())?.width).toBeGreaterThan(before.width * 1.2)
  // Only what it is linked to keeps its colors.
  await expect(map.getByRole('button', { name: /^annex-acc-01,/ })).toHaveClass(/opacity-30/)
  await expect(map.getByRole('button', { name: /^core-sw-02,/ })).not.toHaveClass(/opacity-30/)
  await page.getByRole('button', { name: 'Fit' }).click()
  await expect.poll(() => place(core)).toEqual(before)
  // A drag moves it, and chooses nothing, even when it begins on a device.
  const [x, y] = [before.x + before.width / 2, before.y + before.height / 2]
  await page.mouse.move(x, y)
  await page.mouse.down()
  await page.mouse.move(x + 60, y + 30, { steps: 4 })
  await page.mouse.up()
  await expect.poll(async () => Math.round(((await core.boundingBox())?.x ?? 0) - before.x)).toBe(60)
  await expect(page.getByRole('region', { name: 'core-sw-01' })).toBeHidden()
})

test('a map of one site, with servers, and in other colors', async ({ page }) => {
  await page.goto('/map')
  await page.getByRole('combobox', { name: 'Go to a site or device' }).click()
  await page.getByRole('option', { name: /HQ/ }).click()
  await expect(page).toHaveURL(/folder=\d+/)
  const map = page.getByRole('group', { name: 'Map of HQ' })
  await expect(map.getByRole('button', { name: /^fw-hq-01,/ })).toBeVisible()
  await expect(map.getByRole('button', { name: /^annex/ })).toHaveCount(0)
  await page.getByRole('button', { name: 'View', exact: true }).click()
  await page.getByRole('combobox', { name: 'Color of links' }).selectOption('errors')
  await expect(map.getByRole('button', { name: 'Link Internet to fw-hq-01, no errors' })).toBeAttached()

  await page.getByLabel('Servers and hypervisors').check()
  await expect(map.getByRole('button', { name: /^dc01,/ })).toBeVisible()
  // It is remembered.
  await page.reload()
  await expect(map.getByRole('button', { name: /^dc01,/ })).toBeVisible()
  await page.getByRole('button', { name: 'Legend' }).click()
  await expect(page.getByRole('list', { name: 'Links' })).toContainText('1 per second or more')
  await page.keyboard.press('Escape')

  // What it is linked to leads to the map of that site, and out again.
  await expect(map.getByRole('button', { name: /^Link .*Annex.*, down/ })).toBeAttached()
  await map.getByRole('button', { name: 'Site Annex' }).click()
  await expect(page.getByRole('group', { name: 'Map of Annex' })).toBeVisible()
  await page.getByRole('button', { name: 'All sites' }).click()
  await expect(page.getByRole('group', { name: 'Sites of All hosts' })).toBeVisible()
})

test('the map by role, by VLAN, and with only what routes', async ({ page }) => {
  await page.goto('/map')
  const boxes = page.getByRole('group', { name: /^Map of/ })
  await expect(boxes.getByRole('button', { name: /^core-sw-01,/ })).toBeVisible()
  const settings = page.getByRole('button', { name: 'View', exact: true })
  await settings.click()
  const group = page.getByRole('combobox', { name: 'Group by' })
  await group.selectOption({ label: 'VLAN' })
  await expect(boxes.getByText(/^VLAN /).first()).toBeVisible()
  // Places by hand are those among all devices, by site.
  await expect(page.getByRole('button', { name: 'Edit layout' })).toBeDisabled()
  await group.selectOption({ label: 'Role' })
  await expect(boxes.getByText(/^VLAN /)).toHaveCount(0)
  await page.getByRole('combobox', { name: 'Layer' }).selectOption({ label: 'Layer 3 only' })
  await expect(boxes.getByRole('button', { name: /^annex-acc-01,/ })).toHaveCount(0)
  // It is remembered.
  await page.reload()
  await settings.click()
  await expect(page.getByRole('combobox', { name: 'Layer' })).toHaveValue('3')
  await page.getByRole('combobox', { name: 'Layer' }).selectOption({ label: 'Layer 2 + 3' })
  await group.selectOption({ label: 'Site' })
  await expect(page.getByRole('button', { name: 'Edit layout' })).toBeEnabled()
})

test('a host and its problem lead to the map', async ({ page }) => {
  await page.goto('/map')
  // Turned off, access switches still show when somebody asks for one.
  await page.getByRole('button', { name: 'View', exact: true }).click()
  await page.getByLabel('Access switches').uncheck()
  await expect(page.getByRole('button', { name: /^annex-acc-01,/ })).toHaveCount(0)
  await page.goto('/hosts?q=annex-acc-01')
  await page.getByRole('table', { name: 'Hosts' }).getByRole('link', { name: 'annex-acc-01', exact: true }).click()
  await page.getByRole('main').getByRole('button', { name: 'Tools', exact: true }).click()
  await page.getByRole('link', { name: 'Show on map' }).click()
  await expect(page).toHaveURL(/\/map\?folder=\d+&host=\d+$/)
  await expect(page.getByRole('group', { name: 'Map of Annex' })).toBeVisible()
  const card = page.getByRole('region', { name: 'annex-acc-01' })
  await expect(card.getByRole('button', { name: 'Ping', exact: true })).toBeVisible()
  // It is on the map already.
  await expect(card.getByRole('link', { name: 'Show on map' })).toHaveCount(0)

  await page.goto('/problems')
  await page.getByRole('row').filter({ hasText: 'annex-dist-01' }).getByRole('link', { name: 'Host is down' }).click()
  await page.getByRole('main').getByRole('button', { name: 'Tools', exact: true }).click()
  await page.getByRole('link', { name: 'Show on map' }).click()
  await expect(page.getByRole('region', { name: 'annex-dist-01' })).toContainText('Problem')

  // A server is on no map by itself.
  await page.goto('/hosts?q=dc01')
  await page.getByRole('table', { name: 'Hosts' }).getByRole('link', { name: 'dc01', exact: true }).click()
  await page.getByRole('main').getByRole('button', { name: 'Tools', exact: true }).click()
  await expect(page.getByRole('button', { name: 'Ping', exact: true })).toBeVisible()
  await expect(page.getByRole('link', { name: 'Show on map' })).toHaveCount(0)
})

test('the map is on the page of its site, and on a TV', async ({ page }) => {
  await page.goto('/sites')
  await page.getByRole('link', { name: 'Annex', exact: true }).first().click()
  const card = page.getByRole('region', { name: 'Site map' })
  await expect(card).toContainText('2 down')
  await expect(card.locator('svg title', { hasText: /^annex-dist-01, Down/ })).toBeAttached()
  await card.getByRole('link', { name: 'Open full map' }).click()
  await expect(page.getByRole('group', { name: 'Map of Annex' })).toBeVisible()

  await page.setViewportSize({ width: 1920, height: 1080 })
  await page.getByRole('button', { name: 'TV mode' }).click()
  await expect(page).toHaveURL(/\/tv\/map\?folder=\d+$/)
  await expect(page.getByRole('heading', { name: 'Network map: Annex' })).toBeVisible()
  await expect(page.getByRole('navigation', { name: 'Pages' })).toBeHidden()
  await expect(page.getByRole('region', { name: 'Map' })).toContainText('2 down annex-dist-01, annex-acc-01')
  expect(await page.evaluate(() => [document.documentElement.scrollWidth - innerWidth, document.documentElement.scrollHeight - innerHeight])).toEqual([0, 0])
  await page.keyboard.press('Escape')
  await expect(page).toHaveURL(/\/map\?folder=\d+$/)
})

test('the traffic moves on the map when a person wants it to', async ({ page }) => {
  /** The picture of the moving traffic, as it is now. */
  const now = () => page.locator('canvas').evaluate((c: HTMLCanvasElement) => c.toDataURL())
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await page.goto('/map')
  const map = page.getByRole('group', { name: 'Map of All hosts' })
  await expect(map.getByRole('button', { name: /^core-sw-01,/ })).toBeVisible()
  await expect(page.locator('canvas')).toHaveCount(0)

  const show = page.getByRole('button', { name: 'Show traffic' })
  await show.click()
  await expect(show).toHaveAttribute('aria-pressed', 'true')
  await expect(page.locator('canvas')).toHaveAttribute('data-moving', /^[1-9]/)
  const before = await now()
  await expect.poll(now).not.toBe(before)
  // The map under it can still be used.
  await map.getByRole('button', { name: /^core-sw-01,/ }).click()
  await expect(page.getByRole('region', { name: 'core-sw-01' })).toBeVisible()

  // It is remembered, also on a TV, and stands still for a person who asked
  // for less movement.
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.goto('/tv/map')
  await expect(page.locator('canvas')).toHaveAttribute('data-moving', /^[1-9]/)
  await page.evaluate(() => document.fonts.ready)
  await page.waitForTimeout(500)
  const still = await now()
  await page.waitForTimeout(500)
  expect(await now()).toBe(still)

  await page.goto('/map')
  await show.click()
  await expect(page.locator('canvas')).toHaveCount(0)
})
