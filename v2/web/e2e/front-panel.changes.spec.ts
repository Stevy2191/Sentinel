import { expect, test } from './test'

test('the front panel shows the ports, and its layout can be put right', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 })
  await page.goto('/hosts?q=core-sw-02')
  await page.getByRole('link', { name: 'core-sw-02', exact: true }).first().click()
  const panel = page.getByRole('region', { name: 'Front panel' })

  // The realistic drawing: point at a port, then open it.
  const second = panel.getByRole('button', { name: '0/2: Up, with errors, Camera recorder' })
  await second.hover()
  await expect(page.getByRole('tooltip')).toContainText('1 Gb/s')
  await second.click()
  await expect(page.getByRole('dialog', { name: '0/2' })).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(panel.getByRole('button', { name: /^0\// })).toHaveCount(26)
  await expect(panel.getByText('Errors or nearly full')).toBeHidden()

  await panel.getByRole('button', { name: 'Simple view' }).click()
  await expect(panel.getByRole('button', { name: /^0\// })).toHaveCount(26)
  await expect(panel.getByRole('button', { name: '0/24: Turned off' })).toBeVisible()
  await expect(panel.getByText('Errors or nearly full')).toBeVisible()

  // The last two take modules, which their names do not say.
  await panel.getByRole('button', { name: 'Fix layout' }).click()
  const fix = page.getByRole('dialog', { name: 'Front panel of ES-24-250W' })
  await fix.getByLabel('Group 3, last port').fill('24')
  await expect(fix.getByRole('status')).toContainText('In no group yet: 25 to 26')
  await expect(fix.getByRole('button', { name: 'Save' })).toBeDisabled()
  await fix.getByRole('button', { name: 'Remove group 3' }).click()
  await fix.getByRole('button', { name: 'Add group' }).click()
  await fix.getByLabel('Group 3, type').selectOption('SFP')
  await fix.getByRole('button', { name: 'Save' }).click()
  await expect(fix).toBeHidden()
  await expect(page.getByText('Front panel saved')).toBeVisible()

  await panel.getByRole('button', { name: 'Fix layout' }).click()
  await expect(fix.getByLabel('Group 3, type')).toHaveValue('sfp')
  await fix.getByRole('button', { name: 'Use Sentinel’s own layout' }).click()
  await expect(fix).toBeHidden()
  await panel.getByRole('button', { name: 'Realistic view' }).click()
})
