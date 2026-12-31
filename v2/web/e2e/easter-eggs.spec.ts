import type { Page } from '@playwright/test'
import { expect, test } from './test'

/** Jokes on or off for this test, and the dice and the day always the same: on
 * a special day another line shows, which may be too long for the room it has. */
async function jokes(page: Page, fun: boolean) {
  await page.clock.setFixedTime(new Date(2026, 11, 30, 12))
  await page.addInitScript(() => {
    Math.random = () => 0
  })
  await page.route('**/api/v2/auth/me', async (route) => {
    const res = await route.fetch()
    const me = (await res.json()) as { preferences: object }
    await route.fulfill({ response: res, json: { ...me, preferences: { ...me.preferences, fun } } })
  })
}

const code = async (page: Page) => {
  for (const key of ['ArrowUp', 'ArrowUp', 'ArrowDown', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'ArrowLeft', 'ArrowRight', 'b', 'a']) await page.keyboard.press(key)
}

test('jokes show beside a title, for the code and for a poked eye', async ({ page }) => {
  await jokes(page, true)
  await page.goto('/hosts')
  // Whole, not wrapped out of sight.
  await expect(page.getByTestId('page-joke').locator('p')).toBeInViewport({ ratio: 1 })
  await code(page)
  await expect(page.getByText('The night watch has begun.')).toBeVisible()
  await page.getByTestId('eye-logo').first().click({ clickCount: 5 })
  await expect(page.getByText('Ow. That was my eye.')).toBeVisible()
  await expect(page.getByTestId('eye-logo').first()).toHaveAttribute('data-mood', 'angry')
  await page.goto('/admin/audit')
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
  await expect(page.getByTestId('page-joke')).toHaveCount(0)
})

test('the search knows some words, and finds the hidden articles', async ({ page }) => {
  await jokes(page, true)
  await page.goto('/help')
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
  await expect(page.getByRole('region', { name: 'Hidden' })).toHaveCount(0)
  await page.keyboard.press('Control+k')
  await page.getByRole('combobox', { name: 'Search for' }).fill('coffee')
  await expect(page.getByRole('dialog', { name: 'Search' }).getByRole('status')).toHaveText("418: I'm a teapot.")
  await page.getByRole('combobox', { name: 'Search for' }).fill('easter eggs')
  await expect(page.getByRole('option', { name: /^Easter eggs/ })).toBeVisible()
})

test('with jokes off there are none', async ({ page }) => {
  await jokes(page, false)
  await page.goto('/hosts')
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
  await expect(page.getByTestId('page-joke')).toHaveCount(0)
  await code(page)
  await page.getByTestId('eye-logo').first().click({ clickCount: 5 })
  await page.keyboard.press('Control+k')
  await page.getByRole('combobox', { name: 'Search for' }).fill('coffee')
  await expect(page.getByRole('dialog', { name: 'Search' }).getByRole('status')).toContainText('Nothing found')
  await expect(page.getByText('The night watch has begun.')).toHaveCount(0)
  await expect(page.getByText('Ow. That was my eye.')).toHaveCount(0)
  await page.goto('/help/easter-eggs')
  await expect(page.getByRole('heading', { name: 'No such article' })).toBeVisible()
})
