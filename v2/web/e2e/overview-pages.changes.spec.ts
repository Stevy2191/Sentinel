import type { Page } from '@playwright/test'
import { expect, test } from './test'

const pick = (page: Page) => page.getByRole('button', { name: /^Page:/ })
const box = (page: Page, name: string) => page.locator('main').getByRole('region', { name, exact: true })
const place = async (page: Page, name: string) => {
  const b = await box(page, name).boundingBox()
  if (!b) throw new Error(`no box ${name}`)
  return b
}

test('people put their own Overview together', async ({ page }) => {
  await page.goto('/')
  await pick(page).click()
  await page.getByRole('button', { name: 'New page' }).click()
  const name = page.getByLabel('Name of the page')
  await expect(name).toHaveValue('My overview')
  await name.fill('Wall by the door')

  // A box is drawn before it is added.
  await page.getByRole('button', { name: 'Add a box' }).click()
  const add = page.getByRole('dialog', { name: 'Add a box' })
  await expect(add.getByRole('radio')).toHaveCount(12)
  await add.getByRole('button', { name: /^Sites/ }).click()
  await add.getByText('Availability by site', { exact: true }).click()
  await add.getByRole('button', { name: 'Add box' }).click()
  await expect(add).toBeHidden()
  await expect(box(page, 'Availability by site')).toBeInViewport()
  await page.getByRole('button', { name: 'Add a box' }).click()
  await add.getByRole('button', { name: /^Clock and notes/ }).click()
  await add.getByText('Note', { exact: true }).click()
  await add.getByRole('button', { name: 'Add box' }).click()
  await page.getByRole('textbox', { name: 'Note' }).fill('Call the help desk first.')
  await page.getByRole('button', { name: 'Remove Services by kind' }).click()

  // Dragged past the middle of the one beside it, they change places.
  await page.locator('main').evaluate((m) => m.scrollTo(0, 0))
  const ring = await place(page, 'Hosts')
  const limits = await place(page, 'Services closest to limits')
  const handle = await page.getByRole('button', { name: 'Move Services closest to limits', exact: true }).boundingBox()
  if (!handle) throw new Error('no handle')
  await page.mouse.move(handle.x + 5, handle.y + 5)
  await page.mouse.down()
  await page.mouse.move(handle.x + 5 + ring.x - limits.x, handle.y + 5, { steps: 8 })
  await page.mouse.up()
  await expect.poll(async () => (await place(page, 'Services closest to limits')).x).toBeCloseTo(ring.x, 0)
  expect((await place(page, 'Hosts')).y).toBeGreaterThan(limits.y + 100)

  // And with the keyboard.
  const was = (await place(page, 'Services closest to limits')).width
  await page.getByRole('button', { name: 'Resize Services closest to limits' }).press('ArrowRight')
  await expect.poll(async () => (await place(page, 'Services closest to limits')).width).toBeGreaterThan(was + 50)
  await page.getByLabel('How Services closest to limits looks').selectOption({ label: 'Table by site' })
  await expect(box(page, 'Services by site')).toContainText('HQ')

  await page.getByLabel('Everyone can open it').check()
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(pick(page)).toContainText('Wall by the door')
  await expect(page.getByText('Call the help desk first.')).toBeVisible()
  await expect(box(page, 'Services by kind')).toHaveCount(0)

  // It is still there the next time, and on a phone nothing is cut off.
  await page.reload()
  await expect(pick(page)).toContainText('Wall by the door')
  await page.setViewportSize({ width: 390, height: 844 })
  await expect(page.getByRole('button', { name: 'Change page' })).toBeHidden()
  await page.waitForLoadState('networkidle')
  const found = await page.evaluate(() => {
    const main = document.querySelector('main')!
    const boxes = [...main.querySelectorAll('div, ul, dl, section')].filter((e) => /auto|scroll/.test(getComputedStyle(e).overflowY) && e.scrollHeight > e.clientHeight + 2)
    return { boxes: boxes.map((e) => e.className), wider: main.scrollWidth - main.clientWidth }
  })
  expect(found).toEqual({ boxes: [], wider: 0 })
  await page.setViewportSize({ width: 1280, height: 720 })

  // Sentinel's own is never far.
  await pick(page).click()
  await page.getByRole('button', { name: 'Standard' }).click()
  await expect(page.getByRole('heading', { name: 'Active problems' })).toBeVisible()
  await pick(page).click()
  await page.getByRole('button', { name: 'Wall by the door' }).click()

  // What was changed is not lost without a word.
  await page.getByRole('button', { name: 'Change page' }).click()
  await page.getByRole('button', { name: 'Remove Hosts', exact: true }).click()
  await page.getByRole('link', { name: 'Network map', exact: true }).first().click()
  const leave = page.getByRole('dialog')
  await expect(leave).toBeVisible()
  await page.keyboard.press('Escape')
  await page.getByRole('button', { name: 'Delete page' }).click()
  await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).click()
  await expect(pick(page)).toContainText('Standard')
  await pick(page).click()
  await expect(page.getByRole('button', { name: 'Wall by the door' })).toHaveCount(0)
})

test('a page that is gone gives way to the standard one', async ({ page }) => {
  await page.goto('/?page=999999')
  await expect(page.getByText('That page is not there any more')).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Active problems' })).toBeVisible()
})
