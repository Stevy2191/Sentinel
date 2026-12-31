import type { Page } from '@playwright/test'
import { expect, test } from './test'

/** Each list, a heading that sorts it, and a filter that it has. */
const LISTS: Array<{ at: string; list: string; heading: string; search?: string }> = [
  { at: '/tools/configs', list: 'Devices', heading: 'Device' },
  { at: '/sites', list: 'Sites', heading: 'Site', search: 'annex' },
  { at: '/config/credentials', list: 'Credentials', heading: 'Name' },
  { at: '/admin/users', list: 'People', heading: 'Name' },
  { at: '/config/tags', list: 'Tag groups', heading: 'Group', search: 'criticality' },
]

const heading = (page: Page, list: string, name: string) => page.getByRole('table', { name: list }).getByRole('columnheader', { name, exact: true })

for (const { at, list, heading: name, search } of LISTS) {
  test(`${list} sorts by a heading and is searched`, async ({ page }) => {
    await page.goto(at)
    const by = heading(page, list, name)
    await by.getByRole('button').click()
    await expect(by).toHaveAttribute('aria-sort', /ending$/)
    const way = await by.getAttribute('aria-sort')
    await by.getByRole('button').click()
    await expect(by).not.toHaveAttribute('aria-sort', way ?? '')
    if (!search) return
    await page.getByRole('main').getByRole('searchbox').fill(search)
    await expect(page).toHaveURL(new RegExp(`q=${search}`))
    await expect(page.getByRole('table', { name: list }).locator('tbody tr').first()).toContainText(new RegExp(search, 'i'))
    // It is all in the address.
    await page.reload()
    await expect(page.getByRole('main').getByRole('searchbox')).toHaveValue(search)
  })
}

test('downtimes and the delivery log are sorted by the server', async ({ page }) => {
  for (const [at, list, name] of [['/downtimes', 'Downtimes', 'Reason'], ['/alerting/log', 'Messages', 'Outcome']] as const) {
    await page.goto(at)
    await expect(page.getByRole('table', { name: list }).locator('tbody tr').first()).toBeVisible()
    const by = heading(page, list, name)
    await by.getByRole('button').click()
    await expect(by).toHaveAttribute('aria-sort', 'ascending')
    await expect(page.getByRole('table', { name: list }).locator('tbody tr').first()).toBeVisible()
  }
})

test("a host's services are sorted and filtered", async ({ page }) => {
  await page.goto('/hosts?q=core-sw-01')
  await page.getByRole('link', { name: 'core-sw-01', exact: true }).first().click()
  await page.getByRole('tab', { name: /^Services/ }).click()
  const services = page.getByRole('table', { name: 'Services' })
  const names = services.locator('tbody tr').getByRole('link')
  await services.getByRole('button', { name: 'Service' }).click()
  await expect(services.getByRole('columnheader', { name: 'Service' })).toHaveAttribute('aria-sort', 'ascending')
  const up = await names.allTextContents()
  expect(up.length).toBeGreaterThan(1)
  await services.getByRole('button', { name: 'Service' }).click()
  await expect.poll(() => names.allTextContents()).toEqual([...up].reverse())
})

test('folders and sites are in alphabetical order, the top one first', async ({ page }) => {
  await page.goto('/config/hosts/new?what=device')
  const menu = page.getByRole('combobox', { name: 'Folder' })
  await expect(menu.locator('option').nth(3)).toBeAttached()
  const names = (await menu.locator('option').allTextContents()).map((n) => n.trim()).filter((n) => !/^(Pick|Choose)/.test(n))
  const inOrder = [...names.slice(1)].sort((a, b) => {
    const [x, y] = [a.split(' / '), b.split(' / ')]
    for (const [i, part] of x.entries()) {
      const c = part.localeCompare(y[i] ?? '', 'en-US', { numeric: true })
      if (c !== 0) return c
    }
    return x.length - y.length
  })
  expect(names.slice(1)).toEqual(inOrder)
})
