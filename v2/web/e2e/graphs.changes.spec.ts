import { readFile } from 'node:fs/promises'
import { expect, test } from './test'

test('a graph of two values is put together, zoomed, exported and saved', async ({ page }) => {
  await page.goto('/graphs')
  await page.getByRole('searchbox', { name: 'Find a device' }).fill('core-sw-02')
  await page.getByRole('list', { name: 'Devices' }).getByRole('button', { name: 'core-sw-02' }).click()
  // Its graphs are there right away.
  for (const name of ['CPU', 'Temperature', '0/25']) await expect(page.getByRole('heading', { name, exact: true })).toBeVisible()
  const show = page.getByRole('region', { name: 'What to show' })
  await show.getByRole('searchbox', { name: 'Find a port' }).fill('uplink')
  await show.getByRole('button', { name: /^0\/25/ }).click()
  await expect(show.getByRole('list', { name: 'More of 0/25' })).toContainText('Errors and discards')
  const values = page.getByRole('list', { name: 'Values in the graph' })
  await expect(values.getByRole('listitem')).toHaveCount(2)
  // Compared with something of another device.
  await show.getByRole('button', { name: 'All devices' }).click()
  await page.getByRole('list', { name: 'Devices' }).getByRole('button', { name: 'ups-hq-b' }).click()
  await show.getByRole('button', { name: 'Add Temperature to the graph' }).click()
  await expect(values.getByRole('listitem')).toHaveCount(3)
  await page.getByRole('button', { name: 'Remove core-sw-02 0/25 out' }).click()
  await expect(values.getByRole('listitem')).toHaveCount(2)
  const charts = page.getByRole('region', { name: 'Graph', exact: true }).locator('svg[role=img]')
  // Bits per second and degrees are a graph each.
  await expect(charts).toHaveCount(2)
  await expect(page.getByRole('table', { name: 'Values' })).toContainText('°C')

  const box = await charts.first().boundingBox()
  if (!box) throw new Error('no graph')
  await page.mouse.move(box.x + box.width * 0.4, box.y + 100)
  await page.mouse.down()
  await page.mouse.move(box.x + box.width * 0.7, box.y + 100, { steps: 5 })
  await page.mouse.up()
  await expect(page).toHaveURL(/from=\d+&to=\d+/)
  await page.getByRole('button', { name: 'Zoom out' }).click()
  await expect(page).not.toHaveURL(/from=/)

  const file = async (item: string) => {
    await page.getByRole('button', { name: 'Export' }).click()
    const [download] = await Promise.all([page.waitForEvent('download'), page.getByRole('button', { name: item }).click()])
    return { name: download.suggestedFilename(), content: await readFile(await download.path()) }
  }
  const table = await file('Table (CSV)')
  expect(table.name).toBe('graphs.csv')
  expect(table.content.toString()).toMatch(/^"Time \(UTC\)","core-sw-02 0\/25 in \(bps\)","ups-hq-b Temperature \(C\)"\r\n20/)
  const picture = await file('Picture (PNG)')
  expect(picture.content.subarray(1, 4).toString()).toBe('PNG')
  expect(picture.content.length).toBeGreaterThan(10_000)

  await page.getByRole('button', { name: 'Save as…' }).click()
  const dialog = page.getByRole('dialog', { name: 'Save graph' })
  await dialog.getByLabel('Name').fill('Uplink and heat')
  await dialog.getByLabel('Share with everyone').check()
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(dialog).toBeHidden()
  await expect(page.getByRole('heading', { name: 'Uplink and heat' })).toBeVisible()
  await expect(page).toHaveURL(/\/graphs\?graph=\d+$/)

  await page.getByRole('button', { name: 'Remove ups-hq-b Temperature' }).click()
  await expect(charts).toHaveCount(1)
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(page.getByText('Saved Uplink and heat').first()).toBeVisible()
  await page.reload()
  await expect(values.getByRole('listitem')).toHaveCount(1)

  await page.getByRole('button', { name: 'More', exact: true }).click()
  await page.getByRole('button', { name: 'Delete…' }).click()
  await page.getByRole('dialog', { name: 'Delete graph' }).getByRole('button', { name: 'Delete' }).click()
  await expect(page).toHaveURL(/\/graphs$/)
})

test('a device has its graphs without setting anything up', async ({ page }) => {
  await page.goto('/hosts?q=core-sw-02')
  await page.getByRole('link', { name: 'core-sw-02', exact: true }).first().click()
  await page.getByRole('tab', { name: 'Graphs' }).click()
  for (const name of ['CPU', 'Temperature', '0/25']) await expect(page.getByRole('heading', { name, exact: true })).toBeVisible()
  await expect(page.locator('main svg[role=img]').first()).toBeVisible()
  await page.getByRole('link', { name: 'Open in Graphs' }).first().click()
  await expect(page.getByRole('list', { name: 'Values in the graph' }).getByRole('listitem')).toHaveCount(1)
})
