import { existsSync, readFileSync, readdirSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test as base } from '@playwright/test'

// Every test also fails on an error in the page, such as one of its
// security policy.
const test = base.extend({
  page: async ({ page }, run) => {
    const wrong: string[] = []
    page.on('pageerror', (e) => wrong.push(e.message))
    page.on('console', (m) => m.type() === 'error' && wrong.push(m.text()))
    await run(page)
    expect(wrong).toEqual([])
  },
})

test('taking a building down sends one message', async ({ page }) => {
  await page.goto('')
  await expect(page.getByText('annex-dist-01 is down')).toBeVisible()
  await page.getByRole('button', { name: 'Bring everything back' }).click()
  await expect(page.getByText('All 8 are up')).toBeVisible()
  await page.getByRole('button', { name: 'core-sw-01, up' }).press('Enter')
  await expect(page.getByText('Sent: 1 message. Held back: 7.')).toBeVisible()
  await expect(page.getByRole('button', { name: 'sql-01, cannot be reached' })).toBeVisible()
})

test('the screenshots change with the tabs', async ({ page }) => {
  await page.goto('')
  await page.getByRole('tab', { name: 'A server' }).click()
  const picture = page.getByRole('img', { name: /A server with CPU/ })
  await expect(picture).toBeVisible()
  await expect.poll(() => picture.evaluate((i: HTMLImageElement) => i.naturalWidth)).toBeGreaterThan(0)
})

test('the search on the home page opens the right part of an article', async ({ page }) => {
  await page.goto('')
  const query = page.getByRole('searchbox')
  await query.fill('nothinghasthisword')
  await expect(page.getByText('No article has that')).toBeVisible()
  await query.fill('passkey')
  await page.locator('#hits').getByRole('link', { name: 'Passkeys', exact: true }).click()
  await expect(page).toHaveURL(/\/Sentinel\/wiki\/passkeys\/$/)
  await expect(page.getByRole('heading', { level: 1, name: 'Passkeys' })).toBeVisible()
  await expect(page.locator('.menu [aria-current=page]')).toHaveText('Passkeys')
})

test('a result on the page that is open shows its part', async ({ page }) => {
  await page.goto('wiki/one-outage-one-alert/')
  await page.getByRole('searchbox').fill('hosts behind other hosts')
  await page.locator('#hits a[href*="one-outage-one-alert/#hosts-behind-other-hosts"]').click()
  await expect(page.getByRole('heading', { name: 'Hosts behind other hosts' })).toBeInViewport()
})

test('nothing is wider than a phone', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 740 })
  for (const path of ['', 'wiki/', 'wiki/alert-channels/', 'wiki/install-with-docker-compose/', 'wiki/configuration/']) {
    await page.goto(path)
    expect(await page.evaluate(() => document.documentElement.scrollWidth), path).toBeLessThanOrEqual(360)
  }
})

base('every link inside the site leads somewhere', () => {
  const root = fileURLToPath(new URL('../dist-site/', import.meta.url))
  const pages = readdirSync(root, { recursive: true, encoding: 'utf8' }).filter((f) => f.endsWith('.html'))
  expect(pages.length).toBeGreaterThan(100)
  const broken: string[] = []
  const ids = new Map<string, Set<string>>()
  const idsOf = (file: string) => {
    const known = ids.get(file) ?? new Set([...readFileSync(file, 'utf8').matchAll(/\bid="([^"]+)"/g)].map((m) => m[1] ?? ''))
    ids.set(file, known)
    return known
  }
  for (const page of pages) {
    for (const [, link = ''] of readFileSync(join(root, page), 'utf8').matchAll(/(?:href|src)="([^"]+)"/g)) {
      if (/^(https?|mailto):/.test(link)) continue
      const [path = '', id] = link.split('#')
      const file = path === '' ? join(root, page) : join(root, path.replace(/^\/Sentinel\//, ''), path.endsWith('/') ? 'index.html' : '')
      if ((path !== '' && !path.startsWith('/Sentinel/')) || !existsSync(file) || (id && !idsOf(file).has(id))) broken.push(`${page}: ${link}`)
    }
  }
  expect(broken).toEqual([])
})
