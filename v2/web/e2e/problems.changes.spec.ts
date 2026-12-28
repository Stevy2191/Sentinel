import type { Page } from '@playwright/test'
import { expect, test } from './test'

const rows = (page: Page) => page.getByRole('table', { name: 'Problems' }).locator('tbody tr')

test('acknowledges several problems, changes one and suppresses it', async ({ page }) => {
  await page.goto('/problems?q=annex-dist-01')
  await expect(rows(page)).toHaveCount(1)
  await expect(rows(page)).toContainText('root cause of 4 more')
  await page.getByLabel('Show symptoms').check()
  await expect(rows(page)).toHaveCount(3)
  await expect(page.getByRole('button', { name: 'Acknowledge selected' })).toBeDisabled()
  await page.getByRole('checkbox', { name: 'Select every row on this page' }).check()
  await page.getByRole('button', { name: 'Acknowledge selected' }).click()
  const ack = page.getByRole('dialog', { name: 'Acknowledge 3 problems' })
  await ack.getByLabel('Note').fill('Fiber crew is on site.')
  await ack.getByRole('button', { name: 'Acknowledge' }).click()
  await expect(ack).toBeHidden()
  await expect(page.getByText('3 problems acknowledged')).toBeVisible()
  await expect(rows(page).filter({ hasText: 'alex' })).toHaveCount(3)

  const ssh = rows(page).filter({ hasText: 'port 22' })
  const more = async (what: string) => {
    await ssh.getByRole('checkbox').check()
    await page.getByRole('button', { name: 'More', exact: true }).click()
    await page.getByRole('button', { name: what }).click()
  }
  await more('Change severity…')
  const severity = page.getByRole('dialog', { name: 'Change the severity of the problem' })
  await severity.getByLabel('Severity').selectOption('information')
  await severity.getByLabel('Why').fill('Only used by hand.')
  await severity.getByRole('button', { name: 'Change' }).click()
  await expect(severity).toBeHidden()
  await expect(ssh).toContainText('Information')

  await more('Close…')
  const close = page.getByRole('dialog', { name: 'Close the problem' })
  await close.getByRole('button', { name: 'Close problem' }).click()
  await expect(page.getByText('It closes by itself when the check is OK again')).toBeVisible()
  await expect(close).toBeHidden()

  await more('Suppress…')
  const quiet = page.getByRole('dialog', { name: 'Suppress the problem' })
  await quiet.getByLabel('For how long').selectOption({ label: '1 hour' })
  await quiet.getByRole('button', { name: 'Suppress' }).click()
  await expect(quiet).toBeHidden()
  await expect(ssh).toHaveCount(0)
  await page.getByLabel('Show suppressed').check()
  await expect(ssh).toContainText('Suppressed until')
})

test('a problem that is over says that it needs a fix note, and a comment gives it', async ({ page }) => {
  // The demo has no service desk, so the answers are changed on their way.
  const over = { closed_at: new Date().toISOString(), needs_fix: true, ticket: { number: '101', url: null } }
  await page.route('**/api/v2/problems?*state=unfinished*', async (route) => {
    const response = await route.fetch()
    const body = (await response.json()) as { items: object[] }
    body.items = body.items.map((p, i) => (i === 0 ? { ...p, ...over } : p))
    await route.fulfill({ response, json: body })
  })
  await page.goto('/problems?q=sql-01')
  const row = rows(page).first()
  await expect(row).toContainText('Needs a fix note')
  await row.getByRole('checkbox').check()
  await page.getByRole('button', { name: 'More', exact: true }).click()
  await page.getByRole('button', { name: 'Comment…' }).click()
  const comment = page.getByRole('dialog', { name: 'Comment on the problem' })
  await comment.getByRole('textbox', { name: 'Comment' }).fill('Started the service again.')
  await comment.getByLabel('This fixed it').check()
  const sent = page.waitForRequest((r) => r.url().endsWith('/problems/actions'))
  await comment.getByRole('button', { name: 'Add comment' }).click()
  expect((await sent).postDataJSON()).toMatchObject({ action: 'comment', fixed: true })
  await expect(comment).toBeHidden()
  // The list may be loading again right now.
  await page.unrouteAll({ behavior: 'ignoreErrors' })
})
