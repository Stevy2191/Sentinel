import { expect, test } from './test'

const shot = process.env.SHOTS

test('Back goes to where you came from, as you left it', async ({ page }) => {
  await page.goto('/hosts')
  const back = page.getByRole('button', { name: 'Back', exact: true })
  await expect(page.getByRole('table', { name: 'Hosts' })).toBeVisible()
  await page.getByRole('searchbox').fill('core-sw-02')
  // The box waits for a pause in the typing.
  await expect(page).toHaveURL('/hosts?q=core-sw-02')
  await page.getByRole('link', { name: 'core-sw-02', exact: true }).first().click()
  await page.getByRole('tab', { name: /^Interfaces/ }).click()
  const ports = page.getByRole('table', { name: 'Interfaces' })
  const port = ports.getByRole('link', { name: '0/25', exact: true })
  await port.scrollIntoViewIfNeeded()
  // How far each box in the page is scrolled.
  const places = () => page.getByRole('main').evaluate((m) => [m, ...m.querySelectorAll('*')].map((e) => e.scrollTop).filter((t) => t > 0))
  await expect.poll(async () => (await places()).length).toBeGreaterThan(0)
  const before = await places()
  await port.click()
  await expect(page.getByRole('region', { name: 'Traffic', exact: true })).toBeVisible()
  if (shot) {
    await page.waitForTimeout(800)
    await page.screenshot({ path: `${shot}/port.png` })
  }
  await back.click()
  await expect(port).toBeInViewport()
  await expect.poll(places).toEqual(before)
  await back.click()
  await expect(page).toHaveURL('/hosts?q=core-sw-02')
  // A page of the menu is where it ends, whatever came before.
  await expect(back).toHaveCount(0)
})

test('Back ends at the menu, without going to and fro', async ({ page }) => {
  const back = page.getByRole('button', { name: 'Back', exact: true })
  const menu = page.getByRole('navigation', { name: 'Pages', exact: true })
  const where = page.getByRole('navigation', { name: 'Where you are' })
  await page.goto('/problems')
  await menu.getByRole('link', { name: 'Services', exact: true }).click()
  await expect(page).toHaveURL('/services')
  await expect(back).toHaveCount(0)
  await menu.getByRole('link', { name: 'Hosts', exact: true }).click()
  await page.getByRole('table', { name: 'Hosts' }).getByRole('link', { name: 'core-sw-02', exact: true }).first().click()
  await expect(page).toHaveURL(/\/hosts\/\d+$/)
  const host = new URL(page.url()).pathname
  // To a port and up again by the links, twice.
  for (let i = 0; i < 2; i++) {
    await page.getByRole('tab', { name: /^Interfaces/ }).click()
    await page.getByRole('table', { name: 'Interfaces' }).getByRole('link', { name: '0/25', exact: true }).click()
    await expect(page).toHaveURL(/\/ports\/\d+$/)
    await where.getByRole('link', { name: 'core-sw-02' }).click()
    await expect(page).toHaveURL(`${host}?tab=interfaces`)
  }
  // The way is known after a reload too.
  await page.reload()
  await back.click()
  await expect(page).toHaveURL('/hosts')
  await expect(page.getByRole('table', { name: 'Hosts' })).toBeVisible()
  await expect(back).toHaveCount(0)
})

test('a page opened from a link goes up, a step at a time', async ({ page }) => {
  await page.goto('/hosts?q=core-sw-02')
  await page.getByRole('link', { name: 'core-sw-02', exact: true }).first().click()
  await page.getByRole('tab', { name: /^Interfaces/ }).click()
  const link = await page.getByRole('table', { name: 'Interfaces' }).getByRole('link', { name: '0/25', exact: true }).getAttribute('href')
  const alone = await page.context().newPage()
  await alone.goto(link ?? '')
  const back = alone.getByRole('button', { name: 'Back', exact: true })
  await expect(alone.getByRole('navigation', { name: 'Where you are' })).toContainText('core-sw-02')
  await back.click()
  await expect(alone).toHaveURL(/\/hosts\/\d+\?tab=interfaces$/)
  await back.click()
  await expect(alone).toHaveURL('/hosts')
  await expect(back).toHaveCount(0)
})

test('Back fits on a phone', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto('/hosts/retired')
  await expect(page.getByRole('button', { name: 'Back', exact: true })).toBeVisible()
  if (shot) await page.screenshot({ path: `${shot}/phone.png` })
  expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)).toBeLessThanOrEqual(0)
})
