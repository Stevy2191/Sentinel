import type { Page } from '@playwright/test'
import { expect, test } from './test'

async function open(page: Page, host: string) {
  await page.goto(`/hosts?q=${host}`)
  await page.getByRole('table', { name: 'Hosts' }).getByRole('link', { name: host, exact: true }).click()
  await expect(page.getByRole('heading', { level: 1, name: host })).toBeVisible()
}

test('a host says what it is reached through, and what is behind it', async ({ page }) => {
  await open(page, 'backup-01')
  const place = page.getByRole('region', { name: 'Place in the network' })
  await expect(place).toContainText('Directly')
  await place.getByRole('button', { name: 'Change what is under "Reached through"' }).click()
  const dialog = page.getByRole('dialog', { name: 'What is backup-01 reached through?' })
  await dialog.getByRole('searchbox').fill('core-sw')
  await dialog.getByRole('button', { name: 'core-sw-01' }).click()
  await dialog.getByRole('button', { name: 'core-sw-02' }).click()
  await dialog.getByRole('button', { name: 'Remove core-sw-02' }).click()
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(dialog).toBeHidden()
  await place.getByRole('link', { name: 'core-sw-01' }).click()
  await expect(place.getByRole('link', { name: 'backup-01' })).toBeVisible()

  // What is behind it cannot be chosen: that would be a loop.
  await place.getByRole('button', { name: 'Change what is under "Reached through"' }).click()
  const back = page.getByRole('dialog', { name: 'What is core-sw-01 reached through?' })
  await back.getByRole('searchbox').fill('backup')
  await expect(back.getByText('Nothing found.')).toBeVisible()
  await back.getByRole('button', { name: 'Cancel' }).click()

  // From the other side; this list can be much longer.
  await place.getByRole('button', { name: 'Change what is under "Behind it"' }).click()
  const behind = page.getByRole('dialog', { name: 'What is behind core-sw-01?' })
  await behind.getByRole('searchbox').fill('sql')
  await expect(behind.getByRole('button', { name: 'sql-01' })).toBeVisible()

  // A host behind another one is listed only when asked for.
  await behind.getByRole('searchbox').fill('annex-fs')
  await expect(behind.getByText('Nothing found that is not behind another host yet.')).toBeVisible()
  await behind.getByRole('checkbox', { name: 'Show hosts that are already behind another' }).check()
  await expect(behind.getByRole('button', { name: 'annex-fs-01 behind annex-dist-01' })).toBeVisible()
})

test('a service says what it depends on, and a host can be kept quiet', async ({ page }) => {
  await page.goto('/services?q=web-01')
  await page.getByRole('link', { name: 'Website', exact: true }).click()
  const needs = page.getByRole('region', { name: 'Depends on' })
  await needs.getByRole('button', { name: 'Change' }).click()
  const dialog = page.getByRole('dialog', { name: 'What does Website depend on?' })
  await dialog.getByRole('searchbox').fill('sql-01')
  await dialog.getByRole('button', { name: 'sql-01: SQL' }).click()
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(dialog).toBeHidden()
  await needs.getByRole('link', { name: 'sql-01: SQL' }).click()
  await expect(page.getByRole('region', { name: 'Depends on' })).toContainText('Needed by')

  await open(page, 'print-hq-01')
  await page.getByRole('button', { name: 'More', exact: true }).click()
  await page.getByRole('button', { name: 'Turn alerts off' }).click()
  await expect(page.getByText('Alerts off', { exact: true })).toBeVisible()
  await page.getByRole('button', { name: 'More', exact: true }).click()
  await page.getByRole('button', { name: 'Turn alerts on' }).click()
  await expect(page.getByText('Alerts off', { exact: true })).toBeHidden()
})
