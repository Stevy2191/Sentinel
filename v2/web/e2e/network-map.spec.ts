import { expect, test } from './test'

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
  const search = page.getByRole('searchbox', { name: 'Find on map' })
  await search.fill('nowhere')
  await expect(page.getByText('Not on this map')).toBeVisible()
  await search.fill('10.20.40.')
  await expect(page.getByText('2 found')).toBeVisible()
  await search.press('Enter')
  await expect(page.getByRole('region', { name: 'annex-acc-01' })).toBeVisible()
  await search.press('Enter')
  await expect(page.getByRole('region', { name: 'annex-dist-01' })).toBeVisible()
  await search.press('Escape')
  await page.getByRole('button', { name: 'Close' }).click()

  await page.getByRole('button', { name: 'Fit' }).click()
  const before = await core.boundingBox()
  await page.getByRole('button', { name: 'Zoom in' }).click()
  await expect.poll(async () => (await core.boundingBox())?.width).toBeGreaterThan((before?.width ?? 0) * 1.2)
  await page.getByRole('button', { name: 'Fit' }).click()
  await expect.poll(async () => await core.boundingBox()).toEqual(before)
  // A drag moves it, and chooses nothing, even when it begins on a device.
  if (!before) throw new Error('no device')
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
  await page.getByRole('combobox', { name: 'Map', exact: true }).selectOption({ label: '\u00a0\u00a0HQ' })
  await expect(page).toHaveURL(/folder=\d+/)
  const map = page.getByRole('group', { name: 'Map of HQ' })
  await expect(map.getByRole('button', { name: /^fw-hq-01,/ })).toBeVisible()
  await expect(map.getByRole('button', { name: /^annex/ })).toHaveCount(0)
  await expect(map.getByText('Other sites', { exact: true })).toBeVisible()
  await page.getByRole('combobox', { name: 'Color of links' }).selectOption('errors')
  await expect(page.getByRole('list', { name: 'Links' })).toContainText('1 per second or more')
  await expect(map.getByRole('button', { name: 'Link Internet to fw-hq-01, no errors' })).toBeAttached()

  await page.getByRole('button', { name: 'Map settings' }).click()
  await page.getByLabel('Servers and hypervisors').check()
  await expect(map.getByRole('button', { name: /^dc01,/ })).toBeVisible()
  // It is remembered.
  await page.reload()
  await expect(map.getByRole('button', { name: /^dc01,/ })).toBeVisible()
})
