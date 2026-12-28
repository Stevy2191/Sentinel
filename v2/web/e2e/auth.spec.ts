import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test, type Page } from '@playwright/test'
import { DEMO_FILE, SETUP_PORT, SETUP_STATE, setupCode, sql, totp, type Demo } from './seed'

test.use({ storageState: { cookies: [], origins: [] } })

const demo = () => JSON.parse(readFileSync(DEMO_FILE, 'utf8')) as Demo

async function signIn(page: Page, password: string) {
  await page.getByLabel('Username').fill('alex')
  await page.getByLabel('Password', { exact: true }).fill(password)
  await page.getByRole('button', { name: 'Sign in', exact: true }).click()
}

test.describe('signing in', () => {
  test('goes back to the page that was asked for', async ({ page }) => {
    await page.goto('/hosts?q=core')
    await expect(page).toHaveURL('/login?next=%2Fhosts%3Fq%3Dcore')
    await expect(page).toHaveTitle('Sign in · Sentinel')
    await expect(page.getByLabel('Username')).toBeFocused()
    await signIn(page, demo().password)
    await expect(page.getByRole('heading', { name: 'Second step' })).toBeVisible()
    await page.getByRole('button', { name: 'Use a recovery code' }).click()
    await page.getByLabel('Recovery code').fill('aaaa-bbbb-cccc-dddd')
    await page.getByRole('button', { name: 'Continue' }).click()
    await expect(page.getByLabel('Recovery code')).toHaveAttribute('aria-invalid', 'true')
    await page.getByLabel('Recovery code').fill(demo().recoveryCodes[0] ?? '')
    await page.getByRole('button', { name: 'Continue' }).click()
    await expect(page).toHaveURL('/hosts?q=core')
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Hosts')
  })

  test('the background moves, and stands still for less motion', async ({ page }) => {
    const moving = () => page.getByTestId('circuit').evaluate((el) => el.getAnimations({ subtree: true }).length)
    await page.goto('/login')
    await expect.poll(moving).toBeGreaterThan(0)
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await expect.poll(moving).toBe(0)
  })

  test('says only that it failed', async ({ page }) => {
    await page.goto('/login')
    await page.getByLabel('Username').fill('nobody')
    await page.getByLabel('Password', { exact: true }).fill('a wrong password, long')
    await page.getByRole('button', { name: 'Sign in', exact: true }).click()
    await expect(page.getByRole('alert')).toBeVisible()
    await expect(page.getByLabel('Password', { exact: true })).toHaveValue('')
    await expect(page.getByLabel('Username')).toHaveValue('nobody')
  })

  test('starts over when the second step took too long', async ({ page }) => {
    await page.route('**/api/v2/auth/mfa/verify', (r) =>
      r.fulfill({ status: 401, json: { error: { code: 'unauthorized', message: 'You are not signed in.' } } }),
    )
    await page.goto('/login')
    // Password managers need fixed names, not only generated ids.
    await expect(page.getByLabel('Username')).toHaveAttribute('name', 'username')
    await expect(page.getByLabel('Password', { exact: true })).toHaveAttribute('name', 'password')
    await signIn(page, demo().password)
    const code = page.getByLabel('Code from your authenticator app')
    await expect(code).toHaveAttribute('name', 'totp')
    await expect(code).toHaveAttribute('autocomplete', 'one-time-code')
    await expect(code).toBeFocused()
    await code.fill('123 456')
    await page.getByRole('button', { name: 'Continue' }).click()
    await expect(page.getByRole('alert')).toHaveText('That took too long. Sign in again.')
    await expect(page.getByRole('button', { name: 'Sign in', exact: true })).toBeVisible()
  })

  test('asks for the passkey when there is no authenticator app', async ({ page }) => {
    await page.route('**/api/v2/auth/sign-in', (r) => r.fulfill({ json: { next: 'mfa', second_steps: { authenticator: false, passkey: true } } }))
    await page.goto('/login')
    await signIn(page, demo().password)
    await expect(page.getByRole('button', { name: 'Use a passkey' })).toBeFocused()
    await expect(page.getByLabel('Code from your authenticator app')).toHaveCount(0)
    await page.getByRole('button', { name: 'Use a recovery code' }).click()
    await expect(page.getByLabel('Recovery code')).toBeFocused()
    await expect(page.getByRole('button', { name: 'Use a passkey' })).toBeVisible()
    await expect(page.getByRole('button', { name: 'Use the authenticator app' })).toHaveCount(0)
  })

  test('does not offer a passkey that is not set up', async ({ page }) => {
    await page.route('**/api/v2/auth/sign-in', (r) => r.fulfill({ json: { next: 'mfa', second_steps: { authenticator: true, passkey: false } } }))
    await page.goto('/login')
    await signIn(page, demo().password)
    await expect(page.getByLabel('Code from your authenticator app')).toBeFocused()
    await expect(page.getByRole('button', { name: 'Use a passkey' })).toHaveCount(0)
  })

  test('sets up an authenticator app at the first sign-in', async ({ page }) => {
    const secret = 'JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP'
    const codes = Array.from({ length: 10 }, (_, i) => `aaaa-bbbb-cccc-ddd${i}`)
    let sent: unknown
    await page.route('**/api/v2/auth/sign-in', (r) => r.fulfill({ json: { next: 'mfa_setup' } }))
    await page.route('**/api/v2/auth/mfa/authenticator', (r) => r.fulfill({ json: { secret, otpauth_uri: `otpauth://totp/Sentinel:sam?secret=${secret}` } }))
    await page.route('**/api/v2/auth/mfa/authenticator/confirm', (r) => {
      sent = r.request().postDataJSON()
      return r.fulfill({ json: { recovery_codes: codes } })
    })
    await page.goto('/login')
    await signIn(page, demo().password)
    await expect(page.getByRole('img', { name: 'QR code for your authenticator app' })).toBeVisible()
    await page.getByText('Can’t scan it?').click()
    await expect(page.getByTestId('totp-secret')).toHaveText('JBSW Y3DP EHPK 3PXP JBSW Y3DP EHPK 3PXP')
    await page.getByLabel('Code from your authenticator app').fill('123 456')
    await page.getByRole('button', { name: 'Confirm' }).click()
    await expect(page.getByRole('list', { name: 'Recovery codes' }).getByRole('listitem')).toHaveText(codes)
    await expect(page.getByRole('button', { name: 'Continue' })).toBeDisabled()
    await page.getByLabel('I saved these codes').check()
    await expect(page.getByRole('button', { name: 'Continue' })).toBeEnabled()
    expect(sent).toEqual({ code: '123456' })
  })

  test('asks for a new password after an admin reset', async ({ page }) => {
    let changed = false
    await page.route('**/api/v2/auth/me', (r) =>
      r.fulfill({
        json: {
          user: { id: 9, username: 'sam', display_name: 'Sam', email: null, source: 'local', must_change_password: !changed },
          access: { roles: [], admin: false, permissions: [], scope: [] },
          preferences: { theme: null, time_zone: null, start_page: null, fun: null, closed_groups: null },
          server: { name: 'Sentinel', theme: 'dark', fun: true, eye: true },
        },
      }),
    )
    await page.route('**/api/v2/auth/password', (r) => {
      changed = true
      return r.fulfill({ status: 204 })
    })
    await page.goto('/hosts')
    await expect(page).toHaveURL('/new-password')
    await page.getByLabel('Current password').fill('temporary')
    await page.getByLabel('New password').fill('too short')
    await expect(page.getByText('5 more characters to go.')).toBeVisible()
    await expect(page.getByRole('button', { name: 'Change the password' })).toBeDisabled()
    await page.getByLabel('New password').fill('a much longer password')
    await page.getByRole('button', { name: 'Change the password' }).click()
    await expect(page).toHaveURL('/')
  })
})

test.describe('links from email', () => {
  test('forgot password does not say who has an account', async ({ page }) => {
    await page.route('**/api/v2/auth/password-reset', (r) => r.fulfill({ status: 202 }))
    await page.goto('/login')
    await page.getByRole('link', { name: 'Forgot your password?' }).click()
    await page.getByLabel('Username or email').fill('nobody@example.org')
    await page.getByRole('button', { name: 'Email me a link' }).click()
    await expect(page.getByRole('heading', { name: 'Check your email' })).toBeVisible()
  })

  test('forgot password without email set up says whom to ask', async ({ page }) => {
    await page.goto('/forgot-password')
    await page.getByLabel('Username or email').fill('alex')
    await page.getByRole('button', { name: 'Email me a link' }).click()
    await expect(page.getByRole('alert')).toContainText('Ask an administrator')
  })

  test('a bad reset link offers a new one', async ({ page }) => {
    await page.goto('/reset-password#token=not-a-real-one')
    await expect(page.getByRole('heading', { name: 'This link does not work' })).toBeVisible()
    await expect(page).toHaveURL('/reset-password')
    await page.getByRole('link', { name: 'Get a new link' }).click()
    await expect(page).toHaveURL('/forgot-password')
  })

  test('an invitation makes an account', async ({ page }) => {
    await page.route('**/api/v2/auth/invitation/check', (r) => r.fulfill({ json: { username: 'sam', display_name: 'Sam Lee', email: 'sam@example.org' } }))
    let sent: unknown
    await page.route('**/api/v2/auth/invitation/accept', (r) => {
      sent = r.request().postDataJSON()
      return r.fulfill({ status: 201, json: {} })
    })
    await page.goto('/invite#token=abc')
    const welcome = page.getByRole('heading', { name: 'Welcome, Sam Lee' })
    await expect(welcome).toBeVisible()
    await expect(welcome).toHaveCSS('text-align', 'center')
    await page.getByLabel('Choose a password').fill('green-boats-at-dawn')
    await page.getByRole('button', { name: 'Create my account' }).click()
    await expect(page).toHaveURL('/login')
    expect(sent).toEqual({ token: 'abc', password: 'green-boats-at-dawn' })
  })

  test('the link in an alert acknowledges only when the button is pressed', async ({ page }) => {
    const about = (state: string) => ({
      person: 'Sam Lee',
      open: state === 'open' ? 1 : 0,
      total: 2,
      problems: [
        { id: 7, name: 'core-sw-01 is down', severity: 'high', state, acked_by: state === 'open' ? null : 'sam' },
        { id: 8, name: 'Slow: Ping on edge-01', severity: 'warning', state: 'acknowledged', acked_by: 'alex' },
      ],
    })
    const sent: unknown[] = []
    await page.route('**/api/v2/acknowledge/check', (r) => r.fulfill({ json: about('open') }))
    await page.route('**/api/v2/acknowledge', (r) => {
      sent.push(r.request().postDataJSON())
      return r.fulfill({ json: about('acknowledged') })
    })
    await page.goto('/acknowledge#token=abc')
    await expect(page.getByRole('heading', { name: 'Acknowledge this problem?' })).toBeVisible()
    await expect(page).toHaveURL('/acknowledge')
    await expect(page.getByText('alex is on it')).toBeVisible()
    expect(sent).toEqual([])
    await page.getByRole('button', { name: 'Acknowledge as Sam Lee' }).click()
    await expect(page.getByRole('heading', { name: 'Acknowledged' })).toBeVisible()
    await expect(page.getByText('sam is on it')).toBeVisible()
    expect(sent).toEqual([{ token: 'abc' }])
  })

  test('a used alert link leads to the problems', async ({ page }) => {
    await page.goto('/acknowledge#token=used')
    await expect(page.getByRole('heading', { name: 'This link does not work' })).toBeVisible()
    await expect(page.getByRole('link', { name: 'Open the problems' })).toBeVisible()
  })
})

// One new server, one story: set it up, then use it as its only admin.
test('first-run setup, passkeys and your profile', async ({ page, context, browser }) => {
  test.setTimeout(60_000)
  // Passkeys need a host name; browsers accept localhost without HTTPS.
  const base = `http://localhost:${SETUP_PORT}`
  const cdp = await context.newCDPSession(page)
  await cdp.send('WebAuthn.enable')
  await cdp.send('WebAuthn.addVirtualAuthenticator', {
    options: { protocol: 'ctap2', transport: 'internal', hasResidentKey: true, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true },
  })
  const errors: string[] = []
  page.on('console', (m) => m.type() === 'error' && !m.text().includes('401') && !m.text().includes('422') && !m.text().includes('403') && errors.push(m.text()))

  await page.goto(base)
  await expect(page).toHaveURL(`${base}/setup`)
  const code = setupCode(join(dirname(fileURLToPath(import.meta.url)), SETUP_STATE)).toLowerCase()
  await page.getByRole('button', { name: /Restore it instead/ }).click()
  await page.getByLabel('Setup code').fill(code)
  await page.getByLabel('Backup file').setInputFiles({ name: 'photos.backup', mimeType: 'application/octet-stream', buffer: Buffer.from('holiday photos') })
  await page.getByLabel('Backup key').fill('0000')
  await page.getByRole('button', { name: 'Restore' }).click()
  await expect(page.getByText('This is not a backup key.')).toBeVisible()
  await page.getByRole('button', { name: 'Set up a new Sentinel instead' }).click()

  await page.getByLabel('Setup code').fill('AAAA-AAAA')
  await page.getByLabel('Your name').fill('Alex Morgan')
  await page.getByLabel('Username').fill('alex')
  await page.getByLabel(/^Password/).fill('quiet-otter-maps-the-harbor-42')
  await page.getByLabel('Email').fill('alex@example.org')
  await page.getByRole('button', { name: 'Next' }).click()
  await expect(page.getByLabel('Setup code')).toHaveAttribute('aria-invalid', 'true')
  await page.getByLabel('Setup code').fill(code)
  await page.getByRole('button', { name: 'Next' }).click()

  // Leaving halfway: signing in, with the password alone, continues where it stopped.
  await expect(page.getByRole('heading', { name: 'Server basics' })).toBeVisible()
  await context.clearCookies()
  await page.goto(base)
  await signIn(page, 'quiet-otter-maps-the-harbor-42')
  await expect(page).toHaveURL(`${base}/setup`)
  await expect(page.getByRole('heading', { name: 'Server basics' })).toBeVisible()
  await expect(page.getByLabel('Address')).toHaveValue(base)
  await page.getByLabel('Time zone').selectOption('America/Chicago')
  await page.getByRole('button', { name: 'Next' }).click()
  await expect(page.getByRole('heading', { name: 'Add your first devices' })).toBeVisible()
  await page.getByLabel(/^Name/).fill('core-sw-01')
  await page.getByLabel('IP address or DNS name').fill('10.20.0.2')
  await page.getByRole('button', { name: 'Add device' }).click()
  await expect(page.getByRole('list', { name: 'Added devices' })).toContainText('core-sw-01')
  await page.getByRole('button', { name: 'Next' }).click()
  await expect(page.getByLabel('Send a test to')).toHaveValue('alex@example.org')
  await page.getByRole('radio', { name: 'ntfy' }).check({ force: true })
  await page.getByLabel('Topic').fill('not a topic')
  await page.getByRole('button', { name: 'Save and send a test' }).click()
  await expect(page.getByLabel('Topic')).toHaveAttribute('aria-invalid', 'true')
  await page.getByLabel('Topic').fill('alex-7f3k')
  await page.getByRole('button', { name: 'Save and send a test' }).click()
  // Nothing leaves this server, so it stays on its way.
  await expect(page.getByText('Sending…')).toBeVisible()
  await page.getByRole('button', { name: 'Finish' }).click()
  await expect(page).toHaveURL(`${base}/`)
  await expect(page.getByRole('navigation', { name: 'Pages', exact: true })).toBeVisible()
  await page.goto(`${base}/setup`)
  await expect(page).toHaveURL(`${base}/`)

  // Nobody asks for a second step until there is one; the password confirms.
  await page.goto(`${base}/profile`)
  await expect(page.getByText('Your password alone signs you in.')).toBeVisible()
  sql("UPDATE sessions SET mfa_at = now() - interval '10 minutes'", join(dirname(fileURLToPath(import.meta.url)), SETUP_STATE))
  await page.getByRole('button', { name: 'Add', exact: true }).click()
  await page.getByRole('button', { name: 'Create a passkey' }).click()
  const you = page.getByRole('dialog', { name: 'Confirm it’s you' })
  await you.getByLabel('Your password').fill('quiet-otter-maps-the-harbor-42')
  await you.getByRole('button', { name: 'Continue' }).click()
  const list = page.getByRole('dialog', { name: 'Recovery codes' }).getByRole('listitem')
  await expect(list).toHaveCount(10)
  const codes = await list.allInnerTexts()
  await expect(page.getByRole('button', { name: 'Done' })).toBeDisabled()
  await page.getByLabel('I saved these codes').check()
  await page.getByRole('button', { name: 'Done' }).click()
  await expect(page.getByText('Your password alone signs you in.')).toBeHidden()

  // Alone, a passkey is enough; after a password it is the second step.
  for (const withPassword of [false, true]) {
    await page.getByRole('button', { name: /Your menu/ }).click()
    await page.getByRole('menuitem', { name: 'Sign out', exact: true }).click()
    await expect(page).toHaveURL(`${base}/login`)
    if (withPassword) {
      await signIn(page, 'quiet-otter-maps-the-harbor-42')
      await page.getByRole('button', { name: 'Use a passkey' }).click()
    } else {
      await page.getByRole('button', { name: 'Sign in with a passkey' }).click()
    }
    await expect(page.getByRole('navigation', { name: 'Pages', exact: true })).toBeVisible()
  }

  // Your profile, on the real server: another browser sees the choices.
  await page.goto(`${base}/profile`)
  await expect(page.getByText('Administrator, all sites')).toBeVisible()
  await page.getByLabel('Time zone').selectOption('Europe/Berlin')
  await page.getByLabel('Start page').selectOption('/hosts')
  await page.getByLabel('Theme').selectOption('light')
  await page.getByRole('navigation', { name: 'Pages', exact: true }).getByRole('link', { name: 'Services', exact: true }).click()
  await expect(page.getByRole('dialog', { name: 'Leave without saving?' })).toBeVisible()
  await page.getByRole('button', { name: 'Keep editing' }).click()
  await page.getByRole('button', { name: 'Save' }).click()
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light')
  await expect(page.getByRole('button', { name: 'Save' })).toBeDisabled()

  const other = await browser.newContext({ storageState: { cookies: [], origins: [] } })
  const laptop = await other.newPage()
  await laptop.goto(`${base}/login`)
  await signIn(laptop, 'quiet-otter-maps-the-harbor-42')
  await laptop.getByRole('button', { name: 'Use a recovery code' }).click()
  await laptop.getByLabel('Recovery code').fill(codes[0] ?? '')
  await laptop.getByRole('button', { name: 'Continue' }).click()
  await expect(laptop).toHaveURL(`${base}/hosts`)
  await expect(laptop.locator('html')).toHaveAttribute('data-theme', 'light')

  await page.reload()
  const where = page.getByRole('list', { name: 'Where you are signed in' }).getByRole('listitem')
  // This one, the laptop, and the one that left setup halfway.
  await expect(where).toHaveCount(3)
  await page.getByRole('button', { name: 'Sign out others' }).click()
  await expect(where).toHaveCount(1)
  await laptop.reload()
  await expect(laptop).toHaveURL(`${base}/login?next=%2Fhosts`)
  await other.close()

  // Adding an authenticator app next to the passkey.
  await page.getByRole('button', { name: 'Set up' }).click()
  await page.getByText('Can’t scan it?').click()
  const secret = (await page.getByTestId('totp-secret').innerText()).replace(/\s/g, '')
  await page.getByLabel('Code from your authenticator app').fill(totp(secret))
  await page.getByRole('button', { name: 'Confirm' }).click()
  await expect(page.getByRole('button', { name: 'Replace' })).toBeVisible()
  await expect(page.getByText('9 left')).toBeVisible()

  // Later on, Sentinel asks for the second step again first.
  let asked = false
  await page.route('**/api/v2/auth/mfa/recovery-codes', (r) => {
    if (asked) return r.continue()
    asked = true
    return r.fulfill({ status: 403, json: { error: { code: 'mfa_step_up_required', message: 'Enter your code again.' } } })
  })
  await page.getByRole('button', { name: 'New codes' }).click()
  const confirm = page.getByRole('dialog', { name: 'Confirm it’s you' })
  await confirm.getByRole('button', { name: 'Use a passkey' }).click()
  await expect(page.getByRole('dialog', { name: 'New recovery codes' }).getByRole('listitem')).toHaveCount(10)
  await page.getByLabel('I saved these codes').check()
  await page.getByRole('button', { name: 'Done' }).click()
  await expect(page.getByText('10 left')).toBeVisible()

  await page.getByRole('button', { name: /^Remove / }).click()
  await page.getByRole('button', { name: 'Remove', exact: true }).click()
  await expect(page.getByRole('list', { name: 'Your passkeys' }).getByRole('listitem')).toHaveCount(0)

  // Turned off again in Users and roles: the password is enough.
  await page.goto(`${base}/admin/users`)
  await page.getByRole('button', { name: 'Edit alex' }).click()
  await page.getByLabel('Ask for a second step').uncheck()
  await page.getByRole('button', { name: 'Save' }).click()
  await expect(page.getByRole('cell', { name: 'Off', exact: true })).toBeVisible()
  await context.clearCookies()
  await page.goto(`${base}/login`)
  await signIn(page, 'quiet-otter-maps-the-harbor-42')
  await expect(page.getByRole('navigation', { name: 'Pages', exact: true })).toBeVisible()
  expect(errors).toEqual([])
})
