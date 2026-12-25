import { expect, test } from './test'

test('a target is added, changed and keeps its circuit', async ({ page }) => {
  await page.goto('/latency')
  await page.getByRole('button', { name: '+ Target' }).click()
  const add = page.getByRole('dialog', { name: 'Add a latency target' })
  await add.getByRole('searchbox', { name: 'Host' }).fill('core-sw-02')
  await add.getByRole('button', { name: /core-sw-02/ }).click()
  await add.getByRole('textbox', { name: 'Name' }).fill('Annex over the radio link')
  await add.getByRole('textbox', { name: 'Ask another address' }).fill('10.20.40.2')
  await add.getByRole('combobox', { name: 'Shows this circuit' }).selectOption('Radio link to Annex, HQ')
  await add.getByRole('button', { name: 'Add target' }).click()

  await expect(page.getByRole('heading', { name: 'Annex over the radio link' })).toBeVisible()
  await expect(page.getByRole('main')).toContainText('Radio link to Annex, HQ')
  await page.getByRole('button', { name: 'Change' }).click()
  const edit = page.getByRole('dialog')
  await expect(edit.getByRole('combobox', { name: 'Shows this circuit' })).toHaveValue(/\d+/)
  await edit.getByRole('textbox', { name: 'Warning at a loss of' }).fill('5')
  await edit.getByRole('button', { name: 'Save' }).click()
  await expect(page.getByRole('main')).toContainText('Warning when 5% is lost')
  await expect(page.getByRole('main')).toContainText('Radio link to Annex, HQ')
})
