import { expect, test } from './test'

test.describe('app shell', () => {
  test('lists the pages, opens one, and says where you are', async ({ page }) => {
    const errors: string[] = []
    page.on('pageerror', (e) => errors.push(e.message))
    page.on('console', (m) => m.type() === 'error' && errors.push(m.text()))
    await page.goto('/')
    const nav = page.getByRole('navigation', { name: 'Pages', exact: true })
    for (const name of ['Overview', 'Hosts', 'Services', 'Folders and sites', 'Audit log', 'Settings', 'Help wiki']) {
      await expect(nav.getByRole('link', { name, exact: true })).toBeVisible()
    }
    await nav.getByRole('link', { name: 'Thresholds and settings' }).click()
    await expect(page).toHaveURL('/config/rules')
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Thresholds and settings')
    await expect(page.getByRole('navigation', { name: 'Where you are' })).toHaveText('Configure / Thresholds and settings / Intervals and attempts')
    await expect(page).toHaveTitle('Thresholds and settings · Sentinel demo')
    expect(errors).toEqual([])
  })

  test('the eye in the logo moves, unless its setting is off or the device asks for less motion', async ({ page }) => {
    const fire = page.getByTestId('eye-logo').first().locator('[data-part=fire]')
    await page.emulateMedia({ reducedMotion: 'no-preference' })
    await page.goto('/help')
    await expect(fire).toHaveAttribute('style', /translateY/)

    await page.emulateMedia({ reducedMotion: 'reduce' })
    await page.reload()
    await expect(fire).toBeVisible()
    await page.waitForTimeout(500)
    await expect(fire).not.toHaveAttribute('style', /translateY/)

    await page.emulateMedia({ reducedMotion: 'no-preference' })
    await page.route('**/api/v2/auth/me', async (route) => {
      const res = await route.fetch()
      const me = (await res.json()) as { server: object }
      await route.fulfill({ response: res, json: { ...me, server: { ...me.server, eye: false } } })
    })
    await page.reload()
    await expect(fire).toBeVisible()
    await page.waitForTimeout(500)
    await expect(fire).not.toHaveAttribute('style', /translateY/)
  })

  // What the server refuses is tested there (crates/sentinel-server/tests).
  for (const { who, access, tokens } of [
    { who: 'a viewer', access: { permissions: [], grants: [] }, tokens: false },
    { who: 'an operator', access: { permissions: ['problems.act'], grants: [{ permissions: ['problems.act'], everywhere: true, host_groups: [] }] }, tokens: true },
  ]) {
    test(`${who} has no Admin pages, and ${tokens ? 'their own' : 'no'} API tokens`, async ({ page }) => {
      await page.route('**/api/v2/auth/me', async (route) => {
        const res = await route.fetch()
        const me = (await res.json()) as { access: object }
        await route.fulfill({ response: res, json: { ...me, access: { ...me.access, ...access, admin: false, tokens } } })
      })
      await page.goto('/profile')
      await expect(page.getByRole('heading', { name: 'Security' })).toBeVisible()
      await expect(page.getByRole('heading', { name: 'API tokens' })).toHaveCount(tokens ? 1 : 0)
      const nav = page.getByRole('navigation', { name: 'Pages', exact: true })
      await expect(nav.getByRole('link', { name: 'Hosts', exact: true })).toBeVisible()
      await expect(nav.getByRole('button', { name: 'Admin' })).toHaveCount(0)
      await page.goto('/admin/tokens')
      await expect(page.getByRole('alert')).toContainText('Ask an administrator')
      await expect(page.getByRole('button', { name: '+ New token' })).toHaveCount(0)
    })
  }

  test('remembers a folded group', async ({ page }) => {
    await page.goto('/')
    const admin = page.getByRole('button', { name: 'Admin' })
    await expect(admin).toHaveAttribute('aria-expanded', 'true')
    await admin.click()
    await page.reload()
    await expect(admin).toHaveAttribute('aria-expanded', 'false')
    await expect(page.getByRole('link', { name: 'Audit log' })).toBeHidden()
  })

  test('switches the theme from the keyboard and keeps it', async ({ page }) => {
    await page.goto('/')
    const html = page.locator('html')
    await expect(html).toHaveAttribute('data-theme', 'dark')
    await page.getByRole('button', { name: 'Your menu (Alex Morgan)' }).focus()
    await page.keyboard.press('Enter')
    await expect(page.getByRole('menuitem', { name: 'Your profile' })).toBeFocused()
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('ArrowDown')
    await expect(page.getByRole('menuitemradio', { name: 'Light' })).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(html).toHaveAttribute('data-theme', 'light')
    await page.keyboard.press('Escape')
    await expect(page.getByRole('menu')).toBeHidden()
    await page.reload()
    await expect(html).toHaveAttribute('data-theme', 'light')
  })

  test('follows the computer when asked', async ({ page }) => {
    await page.emulateMedia({ colorScheme: 'light' })
    await page.goto('/')
    await page.getByRole('button', { name: /Your menu/ }).click()
    await page.getByRole('menuitemradio', { name: 'Follow my computer' }).click()
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'light')
    await page.emulateMedia({ colorScheme: 'dark' })
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark')
  })

  test('has a real 404 page', async ({ page }) => {
    await page.goto('/no/such/page')
    await expect(page.getByRole('heading', { name: 'Page not found' })).toBeVisible()
    await page.getByRole('link', { name: 'Go to the start page' }).click()
    await expect(page).toHaveURL('/')
  })

  test('slides the page list over on a phone', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 })
    await page.goto('/')
    await expect(page.getByRole('link', { name: 'Hosts', exact: true })).toBeHidden()
    await page.getByRole('button', { name: 'Open the page list' }).click()
    await page.getByRole('link', { name: 'Hosts', exact: true }).click()
    await expect(page).toHaveURL('/hosts')
    await expect(page.getByRole('dialog', { name: 'Pages' })).toBeHidden()
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)
    expect(overflow).toBeLessThanOrEqual(0)
  })

  test("shows the server's reason and tries again", async ({ page }) => {
    let broken = true
    await page.route('**/api/v2/auth/me', (route) =>
      broken
        ? route.fulfill({ status: 500, json: { error: { code: 'internal', message: 'Something broke on the server.', request_id: 'req-12345678' } } })
        : route.fallback(),
    )
    await page.goto('/')
    await expect(page.getByRole('alert')).toContainText('Something broke on the server.')
    await expect(page.getByRole('alert')).toContainText('req-12345678')
    broken = false
    await page.getByRole('button', { name: 'Try again' }).click()
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(/not up/)
  })
})

test.describe('signed out', () => {
  test.use({ storageState: { cookies: [], origins: [] } })

  test('goes to sign-in and remembers the page', async ({ page }) => {
    await page.goto('/hosts?state=down')
    await expect(page).toHaveURL('/login?next=%2Fhosts%3Fstate%3Ddown')
  })
})
