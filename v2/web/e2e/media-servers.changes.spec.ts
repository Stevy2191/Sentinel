import { expect, test } from './test'

const health = (metric: string, name: string, more: Record<string, unknown> = {}) => ({ name, params: { part: 'health', metric, instance: '' }, recommend: 'watch', now: '0.', state: 'ok', value: 0, unit: '', ...more })

const url = 'https://media.example.org'
// No Silo runs next to these tests; what a real one says is tried in
// crates/sentinel-server/tests/media.rs.
const found = {
  ok: true,
  message: 'Silo d5b08d2b answers in 7 ms.',
  version: 'd5b08d2b',
  read_only: true,
  in_the_open: false,
  missing: [],
  offers: [
    { name: 'Silo answers', params: { part: 'answers', app: 'silo', url, tls_verify: true }, recommend: 'watch', now: 'Silo d5b08d2b answers in 7 ms.', state: 'ok', value: null, unit: '' },
    health('media_errors', 'Errors'),
    health('media_restart_needed', 'Restart needed', { recommend: 'offer' }),
    health('media_titles', 'Library Movies', { recommend: 'graph', value: 12 }),
    health('media_uptime', 'Media server restarted', { recommend: 'offer', value: 3 * 86_400, unit: 's' }),
  ],
}

test('a media server is added with its key', async ({ page }) => {
  let refuse = true
  await page.route('**/api/v2/media/test', (route) => route.fulfill({ json: refuse ? { ...found, ok: false, message: 'Silo answers, but it refused the key.', offers: [] } : found }))
  await page.goto('/config/hosts/new')
  await page.getByRole('link', { name: 'Media server' }).click()
  await expect(page.getByRole('heading', { name: 'Add a media server', level: 1 })).toBeVisible()
  await page.getByRole('textbox', { name: 'Address' }).fill(url)
  await page.getByRole('textbox', { name: 'API key' }).fill('sa_not_a_real_key')
  await page.getByRole('button', { name: 'Connect' }).click()
  await expect(page.getByRole('alert')).toHaveText('Silo answers, but it refused the key.')

  refuse = false
  await page.getByRole('button', { name: 'Connect' }).click()
  await expect(page.getByText('✓ Connected')).toBeVisible()
  await expect(page.getByText('1 library, up for 3 days')).toBeVisible()
  await expect(page.getByText('This key can only read.')).toBeVisible()
  // Every other check needs the first, and a graph is no choice.
  await expect(page.getByRole('checkbox', { name: 'Silo answers' })).toBeDisabled()
  await expect(page.getByRole('checkbox', { name: 'Errors' })).toBeChecked()
  await expect(page.getByRole('checkbox', { name: 'Restart needed' })).not.toBeChecked()
  await expect(page.getByRole('checkbox', { name: 'Library Movies' })).toHaveCount(0)
  const name = page.getByRole('textbox', { name: 'Name' })
  await expect(name).toHaveValue('media')
  await name.fill('media-01')
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'media-01', level: 1 })).toBeVisible()

  // The key is asked again only when the address is on another server.
  await page.getByRole('tab', { name: 'Services' }).click()
  await expect(page.getByRole('table', { name: 'Services' }).locator('tbody tr')).toHaveCount(2)
  await page.getByRole('button', { name: 'Edit Silo answers' }).click()
  const edit = page.getByRole('dialog')
  await edit.getByRole('textbox', { name: 'Address' }).fill('https://elsewhere.example.org')
  await edit.getByRole('button', { name: 'Save' }).click()
  await expect(edit.getByText('Enter the key again, since the address is on another server.')).toBeVisible()
  await edit.getByRole('textbox', { name: 'Address' }).fill(`${url}/silo`)
  await edit.getByRole('button', { name: 'Save' }).click()
  await expect(edit).toBeHidden()
})
