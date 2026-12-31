import type { Page } from '@playwright/test'
import { expect, test } from './test'

async function open(page: Page, name: string) {
  await page.goto(`/hosts?q=${name}`)
  await page.getByRole('link', { name, exact: true }).click()
  await expect(page.getByRole('heading', { name, level: 1 })).toBeVisible()
}

test('a host is cloned, changed, paused and deleted', async ({ page }) => {
  await open(page, 'backup-01')
  await page.getByRole('button', { name: 'More', exact: true }).click()
  await page.getByRole('button', { name: 'Clone…' }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByLabel('Name', { exact: false }).first().fill('backup-01')
  await dialog.getByLabel('IP address').fill('127.0.0.1')
  await dialog.getByRole('button', { name: 'Clone' }).click()
  await expect(dialog).toContainText('already')
  await dialog.getByLabel('Name', { exact: false }).first().fill('backup-99')
  await dialog.getByRole('button', { name: 'Clone' }).click()
  await expect(page.getByRole('heading', { name: 'backup-99', level: 1 })).toBeVisible()
  await expect(page.getByRole('link', { name: 'SSH', exact: true })).toBeVisible()

  // Traceroute needs no privileges, so it works everywhere.
  await page.getByRole('main').getByRole('button', { name: 'Tools', exact: true }).click()
  await page.getByRole('button', { name: 'Traceroute' }).click()
  await expect(page.getByText('Traceroute to 127.0.0.1')).toBeVisible()
  // The demo server runs no checks, and says so.
  await page.getByRole('button', { name: 'Check now' }).click()
  await expect(page.getByText('Checks are not running on this server.')).toBeVisible()

  await page.getByRole('button', { name: 'More', exact: true }).click()
  await page.getByRole('button', { name: 'Edit…' }).click()
  await dialog.getByLabel('IP address').fill('not an address')
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(dialog.getByLabel('IP address')).toHaveAttribute('aria-invalid', 'true')
  await dialog.getByLabel('IP address').fill('10.20.63.99')
  await dialog.getByText('Advanced').click()
  await dialog.getByLabel('Notes').fill('Spare **unit**')
  await dialog.getByLabel('Site', { exact: true }).selectOption({ label: 'Annex' })
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(dialog).toBeHidden()
  await expect(page.getByRole('region', { name: 'About' }).locator('strong')).toHaveText('unit')
  await expect(page.getByRole('main')).toContainText('· Annex')

  await page.getByRole('tab', { name: 'Settings' }).click()
  await page.getByRole('button', { name: 'Change Check every' }).click()
  await dialog.getByLabel('Check every').fill('5')
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(dialog.getByRole('alert')).toBeVisible()
  await dialog.getByLabel('Check every').fill('300')
  await dialog.getByRole('button', { name: 'Save' }).click()
  const row = page.getByRole('table', { name: 'Settings' }).getByRole('row', { name: /^Check every/ })
  await expect(row).toContainText('5 min')
  await expect(row).toContainText('Set on this host')
  await row.getByRole('button').click()
  await dialog.getByRole('button', { name: 'Use the inherited value' }).click()
  await expect(row).toContainText('Default for everything')

  await page.getByRole('region', { name: 'Tags and labels' }).getByRole('button', { name: 'Change' }).click()
  await dialog.getByLabel('Criticality').selectOption({ index: 1 })
  await dialog.getByLabel('Labels as key:value').fill('rack:B7')
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(page.getByRole('region', { name: 'Tags and labels' }).getByTitle('set on this host').first()).toBeVisible()
  await expect(dialog).toBeHidden()
  await expect(page.getByRole('region', { name: 'Labels', exact: true })).toContainText('rack:B7')

  await page.getByRole('button', { name: 'More', exact: true }).click()
  await page.getByRole('button', { name: 'Pause…' }).click()
  await dialog.getByLabel('Why').fill('Moving racks')
  await dialog.getByRole('button', { name: 'Pause' }).click()
  await expect(page.getByText(': Moving racks. Nothing is checked meanwhile.')).toBeVisible()
  await page.getByRole('button', { name: 'Turn on' }).click()
  await expect(page.getByRole('button', { name: 'Turn on' })).toBeHidden()

  await page.getByRole('button', { name: 'More', exact: true }).click()
  await page.getByRole('button', { name: 'Delete…' }).click()
  await dialog.getByRole('button', { name: 'Delete host' }).click()
  await expect(page).toHaveURL('/hosts')
  // Not a count: other tests add hosts at the same time.
  await expect(page.getByRole('link', { name: 'backup-01', exact: true })).toBeVisible()
  await expect(page.getByRole('link', { name: 'backup-99', exact: true })).toHaveCount(0)
})
