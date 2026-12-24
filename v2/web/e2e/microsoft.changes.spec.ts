import { expect, test } from './test'

const TENANT = '11111111-2222-3333-4444-555555555555'
const CLIENT = '66666666-7777-8888-9999-000000000000'
const OBJECT = 'aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee'

const SAM = {
  user: { id: 9, username: 'sam@example.org', display_name: 'Sam Lee', email: null, source: 'entra', must_change_password: false },
  access: { roles: [], admin: false, permissions: [], grants: [], scope: [], tokens: false },
  preferences: { theme: null, time_zone: null, start_page: null, fun: null, closed_groups: null },
  server: { name: 'Sentinel', theme: 'dark', fun: true, eye: true },
}

test('an administrator sets up Microsoft and says who gets in', async ({ page }) => {
  await page.goto('/admin/auth')
  const card = page.getByRole('region', { name: 'Sign in with Microsoft' })
  await expect(card.getByRole('button', { name: 'Test sign-in' })).toBeDisabled()
  await expect(card.getByText('Nobody yet.')).toBeVisible()

  await card.getByLabel('Directory (tenant) ID').fill('contoso')
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(card.getByLabel('Directory (tenant) ID')).toHaveAttribute('aria-invalid', 'true')
  await card.getByLabel('Directory (tenant) ID').fill(TENANT)
  await card.getByLabel('Application (client) ID').fill(CLIENT)
  await card.getByRole('textbox', { name: 'Client secret' }).fill('a made-up secret')
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(page.getByText('Settings saved')).toBeVisible()
  await expect(card.getByRole('textbox', { name: 'Client secret' })).toHaveValue('')

  await card.getByRole('button', { name: 'Add group' }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByRole('textbox', { name: 'Name', exact: true }).fill('Network team')
  await dialog.getByLabel('Object ID').fill('not an id')
  await dialog.getByRole('button', { name: 'Add group' }).click()
  await expect(dialog.getByText('Pick at least one role.')).toBeVisible()
  await dialog.getByRole('checkbox', { name: 'Operator' }).check()
  await dialog.getByRole('button', { name: 'Add group' }).click()
  await expect(dialog.getByLabel('Object ID')).toHaveAttribute('aria-invalid', 'true')
  await dialog.getByLabel('Object ID').fill(OBJECT)
  await dialog.getByRole('button', { name: 'Add group' }).click()
  await expect(dialog).toBeHidden()
  const row = card.getByRole('row', { name: /Network team/ })
  await expect(row).toContainText('Operator')
  await expect(row).toContainText('Every site')

  await row.getByRole('button', { name: 'Edit Network team' }).click()
  await expect(dialog.getByLabel('Object ID')).toHaveValue(OBJECT)
  await dialog.getByRole('button', { name: 'Remove…' }).click()
  await dialog.getByRole('button', { name: 'Remove group' }).click()
  await expect(card.getByText('Nobody yet.')).toBeVisible()

  // Trying it goes to Microsoft with what was saved.
  let asked = new URL('http://nowhere.invalid')
  await page.route('https://login.microsoftonline.com/**', (r) => {
    // Not the browser's own request for the page's icon.
    if (r.request().isNavigationRequest()) asked = new URL(r.request().url())
    return r.fulfill({ contentType: 'text/html', body: '<h1>Microsoft</h1>' })
  })
  await page.route('**/api/v2/auth/microsoft/test', (r) => r.fulfill({ json: { url: `https://login.microsoftonline.com/${TENANT}/oauth2/v2.0/authorize?client_id=${CLIENT}` } }))
  await card.getByRole('button', { name: 'Test sign-in' }).click()
  await expect(page.getByRole('heading', { name: 'Microsoft', exact: true })).toBeVisible()
  expect(asked.searchParams.get('client_id')).toBe(CLIENT)
})

test('the test says what is missing at Microsoft', async ({ page }) => {
  await page.route('**/api/v2/auth/microsoft/finish', (r) =>
    r.fulfill({ json: { result: 'test', username: 'alex@example.org', name: 'Alex Morgan', email: null, groups: [OBJECT], too_many_groups: false, matched: ['Network team'], second_step: false, time_known: true } }),
  )
  await page.goto('/sign-in/microsoft?code=c&state=s')
  await expect(page.getByText('Through Network team')).toBeVisible()
  await expect(page.getByText(/optional claim “amr”/)).toBeVisible()
  await expect(page.getByText('Can be confirmed with Microsoft')).toBeVisible()
  await page.getByRole('link', { name: 'Back to Authentication' }).click()
  await expect(page).toHaveURL('/admin/auth')
})

test('someone from Microsoft confirms there', async ({ page }) => {
  let recent = false
  await page.route('**/api/v2/auth/mfa', (r) => r.fulfill({ json: { authenticator: false, passkeys: 0, recovery_codes_left: 0, recent, microsoft: true } }))
  await page.route('**/api/v2/auth/microsoft/confirm', (r) => r.fulfill({ json: { url: '/health' } }))
  await page.route('**/api/v2/settings', (r) =>
    r.request().method() === 'PUT' && !recent ? r.fulfill({ status: 403, json: { error: { code: 'mfa_step_up_required', message: 'Confirm it’s you.' } } }) : r.fallback(),
  )
  await page.goto('/admin/auth')
  await page.getByLabel('Check new passwords online').click()
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  const confirm = page.getByRole('dialog', { name: 'Confirm it’s you' })
  const opened = page.waitForEvent('popup')
  await confirm.getByRole('button', { name: 'Confirm with Microsoft' }).click()
  await expect(confirm.getByRole('status')).toContainText('other window')
  await (await opened).close()
  recent = true
  await expect(page.getByText('Settings saved')).toBeVisible()
  await page.getByLabel('Check new passwords online').click()
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(page.getByRole('button', { name: 'Save', exact: true })).toBeDisabled()
})

test.describe('at the sign-in page', () => {
  test.use({ storageState: { cookies: [], origins: [] } })

  test('the button is there only when it is set up', async ({ page }) => {
    await page.goto('/login')
    await expect(page.getByRole('button', { name: 'Sign in', exact: true })).toBeVisible()
    await expect(page.getByRole('button', { name: 'Sign in with Microsoft' })).toHaveCount(0)
  })

  test('back from Microsoft, to the page that was asked for', async ({ page }) => {
    let sent: unknown
    let signedIn = false
    await page.route('**/api/v2/auth/options', (r) => r.fulfill({ json: { microsoft: true, eye: true } }))
    await page.route('**/api/v2/auth/microsoft/sign-in', (r) => r.fulfill({ json: { url: '/sign-in/microsoft?code=c&state=s' } }))
    await page.route('**/api/v2/auth/microsoft/finish', (r) => {
      sent = r.request().postDataJSON()
      signedIn = true
      return r.fulfill({ json: { result: 'signed_in', user: SAM.user } })
    })
    await page.route('**/api/v2/auth/me', (r) => (signedIn ? r.fulfill({ json: SAM }) : r.fulfill({ status: 401, json: { error: { code: 'unauthorized', message: 'You are not signed in.' } } })))
    await page.goto('/login?next=%2Fhelp')
    await page.getByRole('button', { name: 'Sign in with Microsoft' }).click()
    await expect(page).toHaveURL('/help')
    expect(sent).toEqual({ code: 'c', state: 's' })
  })

  test('a second step here when Microsoft asked for none', async ({ page }) => {
    await page.route('**/api/v2/auth/microsoft/finish', (r) => r.fulfill({ json: { result: 'second_step', user: SAM.user, next: 'mfa', second_steps: { authenticator: true, passkey: false } } }))
    await page.goto('/sign-in/microsoft?code=c&state=s')
    await expect(page.getByLabel('Code from your authenticator app')).toBeFocused()
    await expect(page).toHaveURL('/login')
  })

  test('says why it did not work', async ({ page }) => {
    // Straight from the server: this browser never started a sign-in.
    await page.goto('/sign-in/microsoft?code=c&state=s')
    await expect(page.getByRole('alert')).toBeVisible()
    await expect(page).toHaveURL('/sign-in/microsoft')
    await page.getByRole('link', { name: 'Back to Sentinel' }).click()
    await expect(page).toHaveURL(/\/login/)
  })
})
