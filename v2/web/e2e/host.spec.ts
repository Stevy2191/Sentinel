import type { Page } from '@playwright/test'
import { expect, test } from './test'

async function open(page: Page, name: string) {
  await page.goto(`/hosts?q=${name}`)
  await page.getByRole('link', { name, exact: true }).click()
  await expect(page.getByRole('heading', { name, level: 1 })).toBeVisible()
}

test('shows what is wrong with a host, and its past', async ({ page }) => {
  const errors: string[] = []
  page.on('console', (m) => m.type() === 'error' && errors.push(m.text()))
  await open(page, 'annex-dist-01')
  await expect(page.getByRole('navigation', { name: 'Where you are' })).toHaveText('Monitor / Hosts / annex-dist-01')
  await expect(page.getByRole('region', { name: 'Open problems' }).getByRole('listitem')).toHaveCount(3)
  await expect(page.getByRole('table', { name: 'Services' }).locator('tbody tr')).toHaveCount(2)

  await open(page, 'core-sw-01')
  await expect(page.getByRole('region', { name: 'Open problems' })).toBeHidden()
  await page.getByRole('button', { name: 'All history' }).click()
  await expect(page).toHaveURL(/\?tab=history$/)
  await expect(page.getByRole('table', { name: 'Problems' }).locator('tbody tr')).toHaveCount(2)
  await expect(page.getByRole('table', { name: 'State changes' }).locator('tbody tr')).toHaveCount(8)
  await expect(page.getByRole('list', { name: 'Changes' })).toContainText('alex added the host')
  expect(errors).toEqual([])
})

test('a host that is not there says so', async ({ page }) => {
  await page.goto('/hosts/999999')
  await expect(page.getByRole('heading', { name: 'Not found' })).toBeVisible()
  await page.getByRole('link', { name: 'All hosts' }).click()
  await expect(page).toHaveURL('/hosts')
})
