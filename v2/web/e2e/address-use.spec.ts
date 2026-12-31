import { expect, test } from './test'

const shot = (page: import('@playwright/test').Page, name: string) => (process.env.SHOTS ? page.screenshot({ path: `${process.env.SHOTS}/${name}.png` }) : undefined)

test('subnets and how full they are', async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 860 })
  await page.goto('/')
  await page.getByRole('link', { name: 'Address use' }).click()
  const table = page.getByRole('table', { name: 'Subnets' })
  const row = (name: string) => table.getByRole('row').filter({ hasText: name })
  await expect(row('10.20.50.0/24')).toContainText(/Office.*50.*HQ.*\d+%.*\d+ of 190.*1 address used twice.*1 DNS name does not match/)
  await expect(row('10.20.90.0/24')).toContainText('Annex office')
  await shot(page, 'address-use')

  const find = page.getByRole('searchbox', { name: 'Address, name or VLAN' })
  await find.fill('10.20.53.9')
  await expect(table.getByRole('row')).toHaveCount(2)
  await expect(row('Phones')).toContainText('10.20.52.0/23')
  await find.fill('vlan 12')
  await expect(row('Printers')).toBeVisible()
  await find.fill('')
  // By a heading, and by what the list can be narrowed to.
  await table.getByRole('button', { name: 'VLAN' }).click()
  await expect(page).toHaveURL(/sort=vlan/)
  await expect(table.getByRole('columnheader', { name: 'VLAN' })).toHaveAttribute('aria-sort', 'ascending')
  const file = page.waitForEvent('download')
  await page.getByRole('button', { name: 'Export' }).click()
  expect((await file).suggestedFilename()).toBe('subnets.csv')

  await page.getByRole('button', { name: 'Needs a look 2' }).click()
  const look = page.getByRole('table', { name: 'Needs a look' })
  await expect(look.getByRole('row').filter({ hasText: 'Used twice' })).toContainText('pc-till-02.example.org')
  await expect(look.getByRole('row').filter({ hasText: 'DNS says 10.20.50.112' })).toContainText('10.20.50.90')
  await shot(page, 'address-look')
})

test('one subnet, address by address', async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 860 })
  await page.goto('/tools/addresses/10-20-50-0-24')
  await expect(page.getByRole('heading', { name: 'Office' })).toBeVisible()
  await expect(page.getByRole('main')).toContainText('VLAN 50')
  const table = page.getByRole('table', { name: 'Addresses in use' })
  await expect(table.getByRole('row').filter({ hasText: '10.20.50.32' })).toContainText(/core-sw-02/)
  await shot(page, 'address-subnet')
  await page.getByRole('button', { name: /^10\.20\.50\.77 .*used by two devices/ }).click()
  await expect(table.getByRole('row')).toHaveCount(3)
  await expect(page).toHaveURL(/address=10\.20\.50\.77/)
  await page.getByRole('button', { name: 'Show all' }).click()
  await expect(table.getByRole('row').filter({ hasText: 'DNS says 10.20.50.112' })).toContainText('10.20.50.90')
  await expect(table.getByRole('row').nth(1)).toContainText('fw-hq-01')

  // A larger one is shown in parts.
  await page.goto('/tools/addresses/10-20-52-0-23')
  await page.getByLabel('Part of the subnet').selectOption('10.20.53.0')
  await expect(table.getByRole('row').nth(1)).toContainText('10.20.53.')

  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto('/tools/addresses/10-20-50-0-24')
  await expect(page.getByRole('heading', { name: 'Office' })).toBeVisible()
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390)
  await shot(page, 'address-phone')

  await page.goto('/tools/addresses/10-99-0-0-24')
  await expect(page.getByText('The subnet was not found.')).toBeVisible()
})

test('a search still being typed does not undo a change of tab', async ({ page }) => {
  await page.goto('/tools/addresses')
  const find = page.getByRole('searchbox', { name: 'Address, name or VLAN' })
  await expect(find).toBeVisible()
  // Both within one task: the search is due before the other tab is drawn.
  await page.evaluate(() => {
    const box = document.querySelector<HTMLInputElement>('main input[type=search]')
    const tab = [...document.querySelectorAll<HTMLButtonElement>('main button[aria-pressed]')].find((b) => b.textContent?.startsWith('Needs a look'))
    if (!box || !tab) throw new Error('no search or tab')
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set?.call(box, 'x')
    box.dispatchEvent(new Event('input', { bubbles: true }))
    return new Promise<void>((done) => setTimeout(() => {
      // Busy until the search is due, then the click comes first.
      const until = performance.now() + 100
      tab.click()
      while (performance.now() < until);
      done()
    }, 250))
  })
  await page.waitForTimeout(500)
  await expect(page).toHaveURL(/show=look/)
  await expect(page.getByRole('table', { name: 'Needs a look' })).toBeVisible()
})
