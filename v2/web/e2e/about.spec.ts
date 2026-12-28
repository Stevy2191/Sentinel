import type { Page } from '@playwright/test'
import { expect, test } from './test'

const mine = { commit: '6b89358000000000000000000000000000000000', at: '2026-12-27T18:30:26Z' }
const newest = { commit: '2e19be6000000000000000000000000000000000', at: '2026-12-28T18:00:08Z' }
const none = { checked_at: '2026-12-28T10:00:00Z', error: null, newer: null }
const changes = Array.from({ length: 12 }, (_, i) => ({ title: `Change ${i + 1}`, commit: `c${i}` }))

/** What the demo cannot have: a published build. */
async function answers(page: Page, about: object) {
  await page.route('**/api/v2/system/about', async (route) => {
    const res = await route.fetch()
    await route.fulfill({ response: res, json: { ...((await res.json()) as object), ...about } })
  })
}

test('About says which Sentinel this is, and leads to GitHub', async ({ page }) => {
  await page.goto('/')
  await page.getByRole('navigation', { name: 'Pages', exact: true }).getByRole('link', { name: 'About', exact: true }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'About' })).toBeVisible()
  const here = page.getByRole('region', { name: 'This Sentinel' })
  await expect(here).toContainText('own build')
  await expect(here).toContainText(/PostgreSQL 16\.\d+, TimescaleDB 2\./)
  await expect(page.getByRole('region', { name: 'Updates' })).toContainText('cannot be compared')
  const report = await page.getByRole('link', { name: 'Report a problem' }).getAttribute('href')
  expect(new URL(report ?? '').searchParams.get('body')).toContain('own build')
})

test('a newer Sentinel shows what is new', async ({ page }) => {
  let found: object = none
  await answers(page, { build: mine, get updates() { return { look: true, ...found } } })
  await page.route('**/api/v2/system/updates/check', (route) => {
    found = { ...none, newer: { build: newest, changes, more: false } }
    return route.fulfill({ json: found })
  })
  await page.goto('/about')
  const card = page.getByRole('region', { name: 'Updates' })
  await expect(card).toContainText('This is the newest Sentinel')
  await card.getByRole('button', { name: 'Check now' }).click()
  await expect(card).toContainText('Update available')
  await expect(card).toContainText(/Build of Dec 28, \d\d:\d\d 2e19be6/)
  await expect(card.getByRole('list', { name: 'What is new' }).getByRole('listitem')).toHaveCount(8)
  await expect(card.getByRole('link', { name: 'All changes on GitHub' })).toHaveAttribute('href', `https://github.com/Stevy2191/Sentinel/compare/${mine.commit}...${newest.commit}`)
})

test('a look that failed says why, and people without the right see no updates', async ({ page }) => {
  await answers(page, { build: mine, updates: { ...none, look: true, error: 'GitHub answered 503.' } })
  await page.goto('/about')
  await expect(page.getByRole('region', { name: 'Updates' })).toContainText('The last look for a newer version failed. GitHub answered 503.')
  await answers(page, { build: mine, updates: null })
  await page.reload()
  await expect(page.getByRole('region', { name: 'This Sentinel' })).toContainText('Build of Dec 27, ')
  await expect(page.getByRole('region', { name: 'Updates' })).toHaveCount(0)
})

test('Sentinel is updated from the page, and it follows along while Sentinel is away', async ({ page }) => {
  let progress: object | null = null
  let away = false
  let asked = 0
  const newer = { build: newest, changes, more: false }
  await page.route('**/api/v2/system/about', async (route) => {
    if (away) return route.abort()
    const res = await route.fetch()
    const about = { ...((await res.json()) as object), build: mine, updates: { ...none, look: true, newer, button: true, progress } }
    return route.fulfill({ response: res, json: about })
  })
  const at = Math.floor(Date.now() / 1000)
  await page.route('**/api/v2/system/update', (route) => {
    asked += 1
    progress = { step: 'backing_up', at, error: null }
    return route.fulfill({ status: 202 })
  })
  await page.goto('/about')
  const card = page.getByRole('region', { name: 'Updates' })
  await card.getByRole('button', { name: 'Update Sentinel' }).click()
  const dialog = page.getByRole('dialog', { name: 'Update Sentinel?' })
  await expect(dialog).toContainText('makes a backup first')
  expect(asked).toBe(0)
  await dialog.getByRole('button', { name: 'Update', exact: true }).click()
  await expect(card.locator('[aria-current=step]')).toContainText('Make a backup')
  await expect(card.getByRole('button')).toHaveCount(0)
  progress = { step: 'downloading', at, error: null }
  await expect(card.locator('[aria-current=step]')).toContainText('Download the new version')
  away = true
  await expect(card.locator('[aria-current=step]')).toContainText('Restart Sentinel', { timeout: 15_000 })
  await expect(page.getByRole('region', { name: 'This Sentinel' })).toBeVisible()
  away = false
  progress = { step: 'updated', at, error: null }
  await expect(card).toContainText('Sentinel was updated', { timeout: 15_000 })
  expect(asked).toBe(1)
})

test('an update that failed says why, and a server without the service shows how to add it', async ({ page }) => {
  const progress = { step: 'failed', at: Math.floor(Date.now() / 1000), error: 'The new version could not be downloaded.' }
  const updates = { ...none, look: true, newer: { build: newest, changes, more: false }, button: true, progress }
  await answers(page, { build: mine, updates })
  await page.goto('/about')
  const card = page.getByRole('region', { name: 'Updates' })
  await expect(card.getByRole('alert')).toContainText('could not be downloaded')
  await expect(card.getByRole('button', { name: 'Update Sentinel' })).toBeVisible()
  await answers(page, { build: mine, updates: { ...updates, button: false, progress: null } })
  await page.reload()
  await card.getByText('Update from this page').click()
  await expect(card).toContainText('sudo sh setup.sh --updates on')
  await expect(card.getByRole('button', { name: 'Update Sentinel' })).toHaveCount(0)
  // People who may not update see neither.
  await answers(page, { build: mine, updates: { ...updates, button: null, progress: null } })
  await page.reload()
  await expect(card).toContainText('Update available')
  await expect(card).not.toContainText('Update from this page')
})
