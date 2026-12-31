import type { Locator, Page } from '@playwright/test'
import { expect, test } from './test'

// They all change the same map: one after the other.
test.describe.configure({ mode: 'default' })

const middle = async (of: Locator): Promise<[number, number]> => {
  const r = await of.boundingBox()
  if (!r) throw new Error('not on the map')
  return [r.x + r.width / 2, r.y + r.height / 2]
}

const drag = async (page: Page, [x, y]: [number, number], [toX, toY]: [number, number]) => {
  await page.mouse.move(x, y)
  await page.mouse.down()
  await page.mouse.move((x + toX) / 2, (y + toY) / 2, { steps: 4 })
  await page.mouse.move(toX, toY, { steps: 4 })
  await page.mouse.up()
}

test('tidying up a map can be undone', async ({ page }) => {
  await page.goto('/map')
  await page.getByRole('button', { name: 'Map settings' }).click()
  const settings = page.getByRole('dialog', { name: 'Map settings' })
  await settings.getByRole('button', { name: 'Tidy up' }).click()
  await expect(settings).toContainText('Tidied up just now by alex')
  await settings.getByRole('button', { name: 'Undo' }).click()
  await expect(settings).not.toContainText('Tidied up')
})

test('a map is changed by hand, saved together, and put back', async ({ page }) => {
  await page.goto('/map')
  const map = page.getByRole('group', { name: 'Map of All hosts' })
  const [one, two] = [map.getByRole('button', { name: /^core-sw-01,/ }), map.getByRole('button', { name: /^core-sw-02,/ })]
  await expect(one).toBeVisible()
  await page.getByRole('button', { name: 'Edit layout' }).click()
  const list = page.getByRole('list', { name: 'Changed by hand' })
  const save = page.getByRole('button', { name: 'Save layout' })
  await expect(save).toBeDisabled()

  // Two that are put on each other's place change places.
  const [a, b] = [await middle(one), await middle(two)]
  await drag(page, a, b)
  await expect(list.getByText('Moved core-sw-01')).toBeVisible()
  await expect.poll(async () => (await middle(one))[0] > (await middle(two))[0]).toBe(a[0] < b[0])
  await page.getByRole('button', { name: 'Undo', exact: true }).first().click()
  await expect(list).toBeHidden()
  await expect.poll(async () => await middle(one)).toEqual(a)

  await one.click()
  await page.getByLabel('Name on this map').fill('Main switch')
  await page.getByRole('button', { name: 'Apply' }).click()
  await expect(map.getByRole('button', { name: /^Main switch,/ })).toBeVisible()

  await page.getByRole('button', { name: 'Draw link' }).click()
  await map.getByRole('button', { name: /^Main switch,/ }).click()
  // With the switches that other tests add, the map can be so far away that
  // its site is one box on top of it. The keys reach it anyway.
  await map.getByRole('button', { name: /^annex-acc-01,/ }).press('Enter')
  // One end cannot be reached.
  await page.getByLabel('Label').fill('Replication')
  await page.getByRole('button', { name: 'Add', exact: true }).click()
  await expect(map.getByRole('button', { name: /^Link .*, Replication · down$/ })).toBeAttached()
  await expect(page.getByRole('list', { name: 'Links' })).toContainText('Drawn by hand')

  // Leaving asks first.
  await page.getByRole('button', { name: 'Cancel' }).click()
  await page.getByRole('button', { name: 'Keep editing' }).click()
  await save.click()
  await expect(page.getByRole('button', { name: 'Edit layout' })).toBeVisible()
  await page.reload()
  await expect(map.getByRole('button', { name: /^Main switch,/ })).toBeVisible()

  // The list says who, and takes each of them back.
  await page.getByRole('button', { name: 'Edit layout' }).click()
  await expect(list.getByRole('listitem')).toHaveCount(2)
  await expect(list).toContainText('alex, just now')
  for (const left of [1, 0]) {
    await list.getByRole('button', { name: 'Undo' }).first().click()
    await expect(list.getByRole('listitem')).toHaveCount(left)
  }
  await save.click()
  // The map looked like that before it was saved, too.
  await expect(page.getByRole('button', { name: 'Edit layout' })).toBeVisible()
  await expect(map.getByRole('button', { name: /^core-sw-01,/ })).toBeVisible()
  await expect(map.getByRole('button', { name: /Replication/ })).toHaveCount(0)
})

test('a site is put in the center, and goes back', async ({ page }) => {
  await page.goto('/map')
  const map = page.getByRole('group', { name: 'Map of All hosts' })
  await expect(map.getByRole('button', { name: /^core-sw-01,/ })).toBeVisible()
  // The data center has only servers.
  await page.getByRole('button', { name: 'Map settings' }).click()
  await page.getByRole('dialog', { name: 'Map settings' }).getByLabel('Servers and hypervisors').check()
  await page.getByRole('button', { name: 'Edit layout' }).click()
  const list = page.getByRole('list', { name: 'Changed by hand' })
  // From far away the sites are one box each: the keys reach the name anyway.
  while (!(await map.getByRole('button', { name: 'Site Annex' }).isVisible())) await page.getByRole('button', { name: 'Zoom in' }).click()
  await map.getByRole('button', { name: 'Site Annex' }).press('Enter')
  await page.getByRole('button', { name: 'Put in the center' }).click()
  await expect(list.getByText('Put Annex in the center')).toBeVisible()
  await map.getByRole('button', { name: 'Site Annex' }).press('Enter')
  await page.getByRole('button', { name: 'Undo center' }).click()
  await expect(list).toBeHidden()
  await page.getByRole('button', { name: 'Cancel' }).click()
  await expect(page.getByRole('button', { name: 'Edit layout' })).toBeVisible()
})

test('a link that is not certain is confirmed with one click', async ({ page }) => {
  await page.goto('/map')
  await page.getByRole('button', { name: 'Edit layout' }).click()
  const map = page.getByRole('group', { name: 'Map of All hosts' })
  const link = map.getByRole('button', { name: /^Link annex-dist-01 to annex-acc-01/ })
  await link.press('Enter')
  const card = page.getByRole('region', { name: 'annex-dist-01 to annex-acc-01' })
  await expect(card).toContainText('Not certain')
  await card.getByRole('button', { name: 'Confirm link' }).click()
  await expect(page.getByRole('list', { name: 'Changed by hand' })).toContainText('annex-dist-01 to annex-acc-01')
  await link.press('Enter')
  await expect(card).toContainText('Cable drawn by hand')
  await page.getByRole('button', { name: 'Cancel' }).click()
})

test('two people who edit the same map hear of each other', async ({ page, context }) => {
  await page.goto('/map')
  await page.getByRole('button', { name: 'Edit layout' }).click()
  const other = await context.newPage()
  await other.goto('/map')
  await other.getByRole('button', { name: 'Edit layout' }).click()
  const rename = async (p: Page, from: RegExp, to: string) => {
    await p.getByRole('group', { name: 'Map of All hosts' }).getByRole('button', { name: from }).click()
    await p.getByLabel('Name on this map').fill(to)
    await p.getByRole('button', { name: 'Apply' }).click()
  }
  await rename(page, /^core-sw-01,/, 'One')
  await expect(page.getByText('Named core-sw-01 “One”')).toBeVisible()
  // The first one has not heard of it yet when they save.
  let hear = () => {}
  const heard = new Promise<void>((done) => (hear = done))
  await page.route(/\/api\/v2\/maps\/\d+\?/, async (r) => {
    await heard
    await r.continue()
  })
  await rename(other, /^core-sw-02,/, 'Two')
  await other.getByRole('button', { name: 'Save layout' }).click()
  await expect(other.getByRole('button', { name: 'Edit layout' })).toBeVisible()

  await page.getByRole('button', { name: 'Save layout' }).click()
  hear()
  await expect(page.getByRole('alert').filter({ hasText: 'alex changed this map' })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Save layout' })).toBeDisabled()
  await page.getByRole('button', { name: 'Add my changes to theirs' }).click()
  const map = page.getByRole('group', { name: 'Map of All hosts' })
  await expect(map.getByRole('button', { name: /^One,/ })).toBeVisible()
  await expect(map.getByRole('button', { name: /^Two,/ })).toBeVisible()
  await page.getByRole('list', { name: 'Changed by hand' }).getByRole('button', { name: 'Undo' }).last().click()
  await expect(map.getByRole('button', { name: /^core-sw-02,/ })).toBeVisible()
  await page.getByRole('list', { name: 'Changed by hand' }).getByRole('button', { name: 'Undo' }).click()
  await page.getByRole('button', { name: 'Save layout' }).click()
  await expect(page.getByRole('button', { name: 'Edit layout' })).toBeVisible()
  await expect(map.getByRole('button', { name: /^core-sw-01,/ })).toBeVisible()
})
