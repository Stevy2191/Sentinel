import type { Page } from '@playwright/test'
import { expect, test } from './test'

// All changes that wait are activated together, also those of the other test.
test.describe.configure({ mode: 'serial' })

/** Looks at what it does, then makes it so. */
async function activate(page: Page) {
  const dialog = page.getByRole('dialog')
  await expect(dialog.getByRole('heading', { name: 'Review changes' })).toBeVisible()
  // Another test may change something in between; then it asks to look again.
  // Or it only takes longer, and the dialog closes after the first wait.
  await expect(async () => {
    if (await dialog.isVisible()) await dialog.getByRole('button', { name: 'Activate' }).click({ timeout: 2_000 })
    await expect(dialog).toBeHidden({ timeout: 2_000 })
  }).toPass({ timeout: 15_000 })
}

test('rules are added, put in order, found, turned off and deleted', async ({ page }) => {
  test.setTimeout(60_000)
  await page.goto('/config/rules')
  const dialog = page.getByRole('dialog')
  const table = page.getByRole('table', { name: 'Rules of Intervals and attempts' })
  await page.getByRole('link', { name: /^Intervals and attempts/ }).click()

  await page.getByRole('button', { name: '+ Rule' }).click()
  await dialog.getByRole('button', { name: '+ Condition' }).click()
  await dialog.getByRole('group', { name: 'Condition 1' }).getByLabel('Site', { exact: true }).selectOption({ label: 'HQ' })
  await dialog.getByRole('button', { name: '+ Condition' }).click()
  await dialog.getByRole('group', { name: 'Condition 2' }).getByLabel('Kind').selectOption('label')
  await dialog.getByRole('group', { name: 'Condition 2' }).getByLabel('Label').fill('rack')
  await dialog.getByRole('button', { name: 'Review' }).click()
  await expect(dialog.getByRole('alert')).toContainText('at least one setting')
  await dialog.getByLabel('Check every').fill('300')
  await dialog.getByLabel('Note').fill('less noise')
  await dialog.getByRole('button', { name: 'Review' }).click()
  await expect(dialog).toContainText('Add rule: Intervals and attempts')
  await expect(dialog).toContainText('2 hosts get other settings')
  await activate(page)
  await expect(table.getByRole('row', { name: /^1 / })).toContainText('Folder HQ, label rack (any value)Check every: 5 min 2 hostsless noise')

  await page.getByRole('button', { name: '+ Rule' }).click()
  await dialog.getByText('Advanced').click()
  await dialog.getByLabel('Host name matches').fill('^core-(')
  await dialog.getByLabel('Tries before it is a problem').fill('5')
  await dialog.getByLabel('Stops applying').fill('2099-01-31T17:00')
  await dialog.getByRole('button', { name: 'Review' }).click()
  await expect(dialog.getByLabel('Host name matches')).toHaveAttribute('aria-invalid', 'true')
  await dialog.getByLabel('Host name matches').fill('^core-')
  await dialog.getByRole('button', { name: 'Review' }).click()
  await activate(page)
  await expect(table.getByRole('row', { name: /^2 / })).toContainText('expires Jan 31, 17:00')

  await page.getByRole('button', { name: 'Move rule 2 up' }).click()
  await expect(table.getByRole('row', { name: /^1 / })).toContainText('^core-')
  await expect(dialog).toBeHidden()
  await page.getByLabel('Find a rule or setting').fill('noise')
  await expect(table.getByRole('row')).toHaveCount(2)
  await page.getByLabel('Find a rule or setting').fill('')

  await page.getByRole('button', { name: 'Edit rule 1' }).click()
  await expect(dialog.getByLabel('Stops applying')).toHaveValue('2099-01-31T17:00')
  await dialog.getByLabel('Turned on').uncheck()
  await dialog.getByRole('button', { name: 'Review' }).click()
  await activate(page)
  await expect(table.getByRole('row', { name: /^1 / })).toContainText('off')

  for (let left = 2; left > 0; left--) {
    await page.getByRole('button', { name: 'Delete rule 1' }).click()
    await expect(dialog).toContainText('Delete rule')
    await activate(page)
    await expect(table.getByRole('button', { name: /^Delete rule/ })).toHaveCount(left - 1)
  }
  await expect(page.getByText('No rules yet.')).toBeVisible()
})

test('a rule gives warning levels to some checks', async ({ page }) => {
  await page.goto('/config/rules')
  await page.getByRole('link', { name: /^Processor, memory, storage and sensors/ }).click()
  await page.getByRole('button', { name: '+ Rule' }).click()
  const dialog = page.getByRole('dialog')
  const storage = dialog.getByRole('group', { name: 'Storage', exact: true })
  await dialog.getByText('Storage', { exact: true }).first().click()
  await dialog.getByText('Memory', { exact: true }).first().click()
  await storage.getByLabel('Warning at').fill('95')
  await storage.getByLabel('Critical at').fill('80')
  await dialog.getByRole('group', { name: 'Memory', exact: true }).getByLabel('Never a problem').check()
  await dialog.getByText('Advanced').click()
  await dialog.getByLabel('Check name matches').fill('^Storage /var')
  await dialog.getByRole('button', { name: 'Review' }).click()
  await expect(dialog.getByRole('alert')).toContainText('warning comes before critical')
  await storage.getByLabel('Warning at').fill('70')
  await dialog.getByRole('button', { name: 'Review' }).click()
  await activate(page)
  const row = page.getByRole('table', { name: 'Rules of Processor, memory, storage and sensors' }).getByRole('row', { name: /^1 / })
  await expect(row).toContainText('Storage: warning at 70 %, critical at 80 %')
  await expect(row).toContainText('Memory: Never a problem')

  await page.getByRole('button', { name: 'Edit rule 1' }).click()
  await expect(dialog.getByRole('group', { name: 'Memory', exact: true }).getByLabel('Never a problem')).toBeChecked()
  await expect(storage.getByLabel('Warning at')).toHaveValue('70')
  await expect(dialog.getByLabel('Check name matches')).toHaveValue('^Storage /var')
})
