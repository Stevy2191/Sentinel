import { expect, test } from './test'

test('rules are added, put in order, found, turned off and deleted', async ({ page }) => {
  await page.goto('/config/rules')
  const dialog = page.getByRole('dialog')
  const table = page.getByRole('table', { name: 'Rules of Intervals and attempts' })
  await page.getByRole('link', { name: /^Intervals and attempts/ }).click()

  await page.getByRole('button', { name: '+ Rule' }).click()
  await dialog.getByRole('button', { name: '+ Condition' }).click()
  await dialog.getByRole('group', { name: 'Condition 1' }).getByLabel('Folder').selectOption({ label: 'HQ' })
  await dialog.getByRole('button', { name: '+ Condition' }).click()
  await dialog.getByRole('group', { name: 'Condition 2' }).getByLabel('Kind').selectOption('label')
  await dialog.getByRole('group', { name: 'Condition 2' }).getByLabel('Label').fill('rack')
  await dialog.getByRole('button', { name: 'Add rule' }).click()
  await expect(dialog.getByRole('alert')).toContainText('at least one setting')
  await dialog.getByLabel('Check every').fill('300')
  await dialog.getByLabel('Note').fill('less noise')
  await dialog.getByRole('button', { name: 'Add rule' }).click()
  await expect(table.getByRole('row', { name: /^1 / })).toContainText('Folder HQ, label rack (any value)Check every: 5 min 2 hostsless noise')

  await page.getByRole('button', { name: '+ Rule' }).click()
  await dialog.getByText('Advanced').click()
  await dialog.getByLabel('Host name matches').fill('^core-(')
  await dialog.getByLabel('Tries before it is a problem').fill('5')
  await dialog.getByLabel('Stops applying').fill('2099-01-31T17:00')
  await dialog.getByRole('button', { name: 'Add rule' }).click()
  await expect(dialog.getByLabel('Host name matches')).toHaveAttribute('aria-invalid', 'true')
  await dialog.getByLabel('Host name matches').fill('^core-')
  await dialog.getByRole('button', { name: 'Add rule' }).click()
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
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(table.getByRole('row', { name: /^1 / })).toContainText('off')

  for (let left = 2; left > 0; left--) {
    await page.getByRole('button', { name: 'Delete rule 1' }).click()
    await dialog.getByRole('button', { name: 'Delete rule' }).click()
    await expect(dialog).toBeHidden()
  }
  await expect(page.getByText('No rules yet.')).toBeVisible()
})
