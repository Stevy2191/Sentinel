import type { APIRequestContext } from '@playwright/test'
import { expect, test } from './test'

// In turn: each makes a token of the same person, and the first counts them.
test.describe.configure({ mode: 'default' })

test('a token is made, shown once, works, and is revoked', async ({ page, playwright, baseURL }) => {
  await page.goto('/profile')
  await expect(page.getByRole('heading', { name: 'No tokens yet' })).toBeVisible()
  await page.getByRole('button', { name: '+ New token' }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByRole('textbox', { name: 'Name' }).fill('backup script')
  await dialog.getByLabel('Works for').selectOption('7 days')
  await dialog.getByRole('button', { name: 'Make token' }).click()
  const token = await dialog.getByLabel('Token', { exact: true }).innerText()
  expect(token).toMatch(/^sntl_/)
  await dialog.getByRole('button', { name: 'I saved it' }).click()

  // It works for a script, which has no session.
  const script = await playwright.request.newContext({ baseURL, storageState: { cookies: [], origins: [] }, extraHTTPHeaders: { Authorization: `Bearer ${token}` } })
  expect((await script.get('/api/v2/hosts')).status()).toBe(200)
  expect((await script.post('/api/v2/folders', { data: { parent_id: 1, name: 'x' } })).status()).toBe(403)

  await page.reload()
  await expect(page.getByRole('table', { name: 'Your API tokens' }).getByRole('row', { name: /^backup script/ })).toContainText('Read')
  // Administrators find everyone's under Admin.
  await page.goto('/admin/tokens')
  const row = page.getByRole('row', { name: /^backup script/ })
  await expect(row).toContainText('alex')
  await expect(row).toContainText('Read')
  await expect(row).toContainText(/In [67] days/)
  await expect(row).toContainText('just now')
  await expect(page.getByText(token)).toHaveCount(0)
  await page.getByRole('button', { name: 'Revoke backup script' }).click()
  await dialog.getByRole('button', { name: 'Revoke', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'No tokens yet' })).toBeVisible()
  expect((await script.get('/api/v2/hosts')).status()).toBe(401)
  await script.dispose()
})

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
  await page.getByRole('dialog').getByRole('button', { name: 'Connect' }).click()
  const command = await page.getByLabel('Command', { exact: true }).textContent()
  expect(command).toContain('claude mcp add --transport http sentinel ')
  const token = /Bearer (\S+?)"/.exec(command ?? '')?.[1] ?? ''
  await page.getByRole('button', { name: 'I saved it' }).click()

  // Without the cookies of the browser.
  const outside = await playwright.request.newContext({ baseURL, storageState: { cookies: [], origins: [] } })
  const ask = assistant(outside, token)
  await ask('overview', {})
  const hosts = JSON.parse(await ask('read', { path: '/hosts', query: { q: 'print-hq-01' } })) as Array<{ id: number }>
  const host = hosts[0]?.id
  await ask('propose_changes', {
    title: 'Watch the web page of the printer',
    why: 'print-hq-01 only answers ping. Its web page shows when the printer itself hangs.',
    steps: [
      { method: 'PUT', path: `/hosts/${host}`, body: { notes: 'Second floor, next to the elevator' } },
      { method: 'POST', path: `/hosts/${host}/services`, body: { name: 'Web page', kind: 'tcp', params: { port: 443 } } },
    ],
  })
  await ask('propose_changes', { title: 'Name the printer differently', why: 'A test.', steps: [{ method: 'PUT', path: `/hosts/${host}`, body: { name: 'print-hq-99' } }] })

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
  await page.getByRole('article', { name: 'Name the printer differently' }).getByRole('button', { name: 'No' }).click()
  await page.getByRole('dialog').getByLabel(/Why/).fill('The name is on its label')
  await page.getByRole('dialog').getByRole('button', { name: 'Say no' }).click()
  await expect(page.getByText('Nothing waits.')).toBeVisible()
  await expect(page.getByRole('region', { name: 'Recent activity' })).toContainText('You said no: Name the printer differently')

  // Off again: the same token opens nothing.
  await page.getByRole('button', { name: 'Turn off' }).click()
  await expect(page.getByRole('button', { name: 'Turn on' })).toBeVisible()
  const r = await outside.post('/mcp', { headers: { authorization: `Bearer ${token}` }, data: { jsonrpc: '2.0', id: 1, method: 'ping' } })
  expect(r.status()).toBe(404)
  await outside.dispose()
  await page.goto('/profile')
  await page.getByRole('button', { name: 'Revoke Claude' }).click()
  await page.getByRole('dialog').getByRole('button', { name: 'Revoke', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'No tokens yet' })).toBeVisible()
})
