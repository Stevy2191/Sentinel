import { createHash } from 'node:crypto'
import type { APIRequestContext } from '@playwright/test'
import { expect, test } from './test'

// Both turn assistants on and off.
test.describe.configure({ mode: 'default' })

/** Asks as an assistant does: only its token, no browser. */
function assistant(request: APIRequestContext, token: string) {
  return async (tool: string, args: object) => {
    const r = await request.post('/mcp', {
      headers: { authorization: `Bearer ${token}`, accept: 'application/json, text/event-stream' },
      data: { jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name: tool, arguments: args } },
    })
    expect(r.status()).toBe(200)
    const { result } = (await r.json()) as { result: { content: Array<{ text: string }>; isError?: boolean } }
    const text = result.content[0]?.text ?? ''
    expect(result.isError ?? false, text).toBe(false)
    return text
  }
}

test('an assistant is connected, proposes, and waits for a yes', async ({ page, playwright, baseURL }) => {
  await page.goto('/config/integrations')
  const row = page.getByRole('region', { name: 'AI assistants' })
  await expect(row).toContainText('Off')
  await row.getByRole('link', { name: 'Open' }).click()
  await page.getByRole('button', { name: 'Turn on' }).click()

  await page.getByRole('button', { name: '+ Connect' }).click()
  await page.getByRole('dialog').getByLabel('App').selectOption('Claude Code')
  await page.getByRole('dialog').getByLabel('It may').selectOption('Look, test and propose')
  await page.getByRole('dialog').getByRole('button', { name: 'Connect' }).click()
  const command = await page.getByLabel('Command', { exact: true }).textContent()
  expect(command).toContain('claude mcp add --transport http sentinel ')
  const token = /Bearer (\S+?)"/.exec(command ?? '')?.[1] ?? ''
  await page.getByLabel('App', { exact: true }).selectOption('LM Studio (local models)')
  await expect(page.getByLabel('mcp.json', { exact: true })).toContainText(`"Authorization": "Bearer ${token}"`)
  await page.getByRole('button', { name: 'I saved it' }).click()

  // Without the cookies of the browser.
  const outside = await playwright.request.newContext({ baseURL, storageState: { cookies: [], origins: [] } })
  const ask = assistant(outside, token)
  await ask('overview', {})
  const hosts = JSON.parse(await ask('read', { path: '/hosts', query: { q: 'print-hq-01' } })) as Array<{ id: number }>
  const host = hosts[0]?.id
  const links = `/api/v2/hosts/${host}/relatives`
  const { parents } = (await (await page.request.get(links)).json()) as { parents: Array<{ id: number }> }
  const [other] = JSON.parse(await ask('read', { path: '/hosts', query: { q: 'core-sw-01' } })) as Array<{ id: number }>
  await page.request.put(links, { data: { parents: [other?.id] } })
  await ask('propose_changes', {
    title: 'Watch the web page of the printer',
    why: 'print-hq-01 only answers ping. Its web page shows when the printer itself hangs.',
    steps: [
      { method: 'PUT', path: `/hosts/${host}`, body: { notes: 'Second floor, next to the elevator' } },
      { method: 'POST', path: `/hosts/${host}/services`, body: { name: 'Web page', kind: 'tcp', params: { port: 443 } } },
    ],
  })
  const plan = await ask('propose_changes', { title: 'Name the printer differently', why: 'A test.', steps: [{ method: 'PUT', path: `/hosts/${host}`, body: { name: 'print-hq-99' } }, { method: 'PUT', path: `/hosts/${host}/relatives`, body: { parents: [] } }] })

  await page.reload()
  const first = page.getByRole('article', { name: 'Watch the web page of the printer' })
  await expect(first).toContainText('print-hq-01')
  await expect(first).toContainText('Second floor')
  if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT })
  await first.getByRole('button', { name: 'Yes, do it' }).click()
  await expect(first).toBeHidden()
  await page.goto(`/hosts/${host}`)
  await expect(page.getByText('Web page').first()).toBeVisible()

  await page.goto('/config/integrations/mcp')
  const second = page.getByRole('article', { name: 'Name the printer differently' })
  // The number that the assistant knows it by.
  await expect(second.getByRole('heading')).toContainText(`Plan ${(JSON.parse(plan) as { proposal: number }).proposal}`)
  await expect(second).toContainText('Takes awayprint-hq-01 behind core-sw-01')
  const menu = page.getByRole('navigation', { name: 'Pages' }).getByRole('link', { name: /^Integrations/ })
  await expect(menu).toHaveText(/1 waiting for your yes/)
  await second.getByRole('button', { name: 'No' }).click()
  await page.getByRole('dialog').getByLabel(/Why/).fill('The name is on its label')
  await page.getByRole('dialog').getByRole('button', { name: 'Say no' }).click()
  await expect(page.getByText('Nothing waits.')).toBeVisible()
  await expect(menu).toHaveText('Integrations')
  await page.request.put(links, { data: { parents: parents.map((p) => p.id) } })
  await expect(page.getByRole('region', { name: 'Recent activity' })).toContainText('alex said no: Name the printer differently')

  // Shut out with one click, and in again.
  const claude = page.getByRole('listitem', { name: 'Claude' })
  const ping = async () => (await outside.post('/mcp', { headers: { authorization: `Bearer ${token}` }, data: { jsonrpc: '2.0', id: 1, method: 'ping' } })).status()
  await claude.getByRole('button', { name: 'Shut out Claude' }).click()
  await expect(claude.getByRole('button', { name: 'Let Claude in' })).toBeVisible()
  expect(await ping()).toBe(401)
  await claude.getByRole('button', { name: 'Let Claude in' }).click()
  await expect(claude.getByLabel('Claude may')).toHaveValue('propose')
  expect(await ping()).toBe(200)
  await claude.getByLabel('Claude may').selectOption('Only look')
  await expect(claude.getByLabel('Claude may')).toHaveValue('look')

  // Off for all.
  await page.getByRole('button', { name: 'Turn off' }).click()
  await expect(page.getByRole('button', { name: 'Turn on' })).toBeVisible()
  expect(await ping()).toBe(404)
  await outside.dispose()
})

test('an app without a key signs in, and is shut out', async ({ page, playwright, baseURL }) => {
  await page.request.put('/api/v2/settings', { data: { changes: { 'assistants.enabled': true, 'assistants.address': baseURL } } })
  const outside = await playwright.request.newContext({ baseURL, storageState: { cookies: [], origins: [] } })
  // The app's own web server, on this computer.
  const back = 'http://localhost:43117/callback'
  await page.route(`${back}*`, (r) => r.fulfill({ body: 'Back in the app' }))
  const { client_id } = (await (await outside.post('/oauth/register', { data: { client_name: 'Phone app', redirect_uris: [back] } })).json()) as { client_id: string }
  const verifier = 'kept-by-the-app-'.repeat(4)
  const asks = new URLSearchParams({
    response_type: 'code',
    client_id,
    redirect_uri: back,
    state: 'x',
    code_challenge: createHash('sha256').update(verifier).digest('base64url'),
    code_challenge_method: 'S256',
  })
  await page.goto(`/connect-assistant?${asks}`)
  await expect(page.getByRole('heading', { name: 'Let Phone app in?' })).toBeVisible()
  await expect(page.getByLabel('It may')).toHaveValue('look')
  if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT })
  await page.getByRole('button', { name: 'Cancel' }).click()
  await page.waitForURL(/error=access_denied/)
  await page.goto(`/connect-assistant?${asks}`)
  await page.getByRole('button', { name: 'Let it in' }).click()
  await page.waitForURL(/code=/)
  const code = new URL(page.url()).searchParams.get('code') ?? ''
  const r = await outside.post('/oauth/token', { form: { grant_type: 'authorization_code', client_id, redirect_uri: back, code, code_verifier: verifier } })
  const { access_token } = (await r.json()) as { access_token: string }
  await assistant(outside, access_token)('overview', {})

  await page.goto('/config/integrations/mcp')
  const row = page.getByRole('listitem', { name: 'Phone app' })
  await expect(row).toContainText('Last here')
  await expect(row.getByRole('button', { name: /New key/ })).toHaveCount(0)
  await row.getByRole('button', { name: 'Shut out Phone app' }).click()
  await expect(row.getByRole('button', { name: 'Let Phone app in' })).toBeVisible()
  expect((await outside.post('/mcp', { headers: { authorization: `Bearer ${access_token}` }, data: {} })).status()).toBe(401)
  await row.getByRole('button', { name: 'Remove Phone app' }).click()
  await page.getByRole('dialog').getByRole('button', { name: 'Remove' }).click()
  await expect(row).toBeHidden()
  await page.request.put('/api/v2/settings', { data: { changes: { 'assistants.enabled': false, 'assistants.address': null } } })
})
