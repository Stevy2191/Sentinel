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

test('a media server is added with its key, and has a page', async ({ page }) => {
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

  // Its page, with what Silo would say.
  const id = /hosts\/(\d+)/.exec(page.url())![1]
  const at = Math.floor(Date.now() / 1000)
  const value = (metric: string, instance: string, now: number | string, unit = '', high: number | null = null) => ({ metric, instance, label: '', unit, value: typeof now === 'number' ? now : null, text: typeof now === 'string' ? now : null, low: null, high, at })
  await page.route(`**/api/v2/hosts/${id}/media`, (route) =>
    route.fulfill({ json: { app: 'silo', name: 'Silo', url, service_id: 1, read_at: at, disks: [{ name: 'Media', percent: 91, used_bytes: 9.1e12, total_bytes: 1e13, full_in_days: 8, pace_known: true }] } }),
  )
  await page.route(`**/api/v2/hosts/${id}/values`, (route) =>
    route.fulfill({
      json: [
        value('media_streams', '', 3, '', 7),
        value('media_converted', '', 1),
        value('media_bandwidth', '', 0, 'bps', 61_000_000),
        value('media_bandwidth_5m', '', 2_400_000, 'bps'),
        value('media_errors', '', 0),
        value('media_warnings', '', 6),
        value('media_cpu_pct', '', 18, '%'),
        value('media_titles', 'Movies', 1200),
        value('media_added', 'Movies', 14),
        value('media_part_state', 'PostgreSQL', 'running'),
        value('media_part_state', 'Redis', 'stopped'),
      ],
    }),
  )
  const what = { show: null, season: null, episode: null, player: 'TV app', method: 'direct', length: 6720 }
  await page.route(`**/api/v2/hosts/${id}/media/watching`, (route) =>
    route.fulfill({
      json: {
        message: null,
        streams: [
          { ...what, who: 'Robin', title: 'Example Movie', picture: '4K', picture_sent: '4K', bandwidth: 11_000_000, position: 2460, paused: false },
          { ...what, who: 'Sam', title: 'The One', show: 'Sample Show', season: 2, episode: 4, player: 'Phone', method: 'converted', picture: '4K', picture_sent: '1080p', bandwidth: 6_000_000, position: 720, length: 2880, paused: true },
        ],
      },
    }),
  )
  await page.route(`**/api/v2/hosts/${id}/media/watched?*`, (route) => route.fulfill({ json: { message: null, items: [{ ...what, who: 'Robin', title: 'Another Movie', started: at - 86_400, played: 6480 }] } }))
  await page.goto(`/hosts/${id}`)
  const glance = page.getByRole('list', { name: 'At a glance' })
  await expect(glance).toContainText('3 streams')
  await expect(glance).toContainText('1 converted · 24 h high 7')
  // A player that fetched ahead is not one that gets nothing.
  await expect(glance).toContainText('Sent in the last minute0 b/s5 min average 2.4 Mb/s · 24 h high 61 Mb/s')
  await expect(page.getByText('0 errors, 6 warnings')).toBeVisible()
  await expect(page.getByRole('link', { name: '6 warnings' })).toHaveAttribute('href', `${url}/admin/logs?level=warn`)
  // It did not report how long it is up.
  await expect(glance).not.toContainText('Up for')
  await expect(page.getByRole('table', { name: 'Libraries' }).getByRole('row', { name: 'Movies' })).toContainText('1,200')
  await expect(page.getByRole('table', { name: 'Disks' })).toContainText('91%')
  await expect(page.getByText('✕ Stopped')).toBeVisible()
  await expect(page.getByRole('tab', { name: 'All data' })).toBeVisible()
  const playing = page.getByRole('table', { name: 'Now playing' })
  await expect(playing.getByRole('row', { name: 'Robin' })).toContainText('41 min of 1 h 52 min')
  await expect(playing.getByRole('row', { name: 'Sam' })).toContainText('Sample Show, S2 E4: The One')
  await expect(playing.getByRole('row', { name: 'Sam' })).toContainText('4K to 1080p')
  await page.getByRole('button', { name: 'Watch history' }).click()
  await expect(page.getByRole('table', { name: 'Watch history' }).getByRole('row', { name: 'Another Movie' })).toContainText('1 h 48 min of 1 h 52 min')
})
