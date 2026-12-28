import { expect, test } from './test'

const PIXEL = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==', 'base64')

test('an administrator chooses what the map of the sites stands on', async ({ page }) => {
  await page.goto('/admin/settings')
  const card = page.getByRole('region', { name: 'Map of the sites' })
  await card.getByLabel('Background').selectOption('own')
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(card.getByText('Type the address of your map server.')).toBeVisible()
  await card.getByLabel('Address of its pictures').fill('https://maps.example.org/{z}/{x}/{y}.png')
  await card.getByLabel('Credit').fill('© Example maps')
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(page.getByText('Settings saved')).toBeVisible()

  const referers = new Set<string | undefined>()
  await page.route('https://maps.example.org/**', async (route) => {
    referers.add(await route.request().headerValue('referer') ?? undefined)
    await route.fulfill({ contentType: 'image/png', body: PIXEL })
  })
  await page.goto('/maps')
  await expect(page.getByText('© Example maps')).toBeVisible()
  await expect.poll(() => page.locator('.map-tiles img').evaluateAll((all) => all.length > 0 && all.every((i) => (i as HTMLImageElement).naturalWidth > 0))).toBe(true)
  // The server's address, and not which page.
  expect([...referers]).toEqual([`${new URL(page.url()).origin}/`])

  // One that does not answer is said, and the sites still show.
  await page.unroute('https://maps.example.org/**')
  await page.route('https://maps.example.org/**', (route) => route.abort())
  await page.reload()
  await expect(page.getByText('The background did not load.')).toBeVisible()
  await expect(page.getByRole('group', { name: 'Map of the sites' }).getByRole('button', { name: /^HQ, / })).toBeVisible()

  await page.goto('/admin/settings')
  await card.getByLabel('Background').selectOption('off')
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(page.getByText('Settings saved')).toBeVisible()
})
