import { expect, test } from './test'

test('search opens with "/" and goes to hosts, services, folders, pages and help', async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Overview', level: 1 })).toBeVisible()
  await page.keyboard.press('/')
  const box = page.getByRole('combobox', { name: 'Search for' })
  const option = page.getByRole('option')
  await expect(box).toBeFocused()

  await box.fill('10.20.0.2')
  await expect(option.first()).toContainText('core-sw-01')
  await expect(option.first()).toContainText('UP')
  await box.press('Enter')
  await expect(page.getByRole('heading', { name: 'core-sw-01', level: 1 })).toBeVisible()
  await page.getByRole('link', { name: 'HQ', exact: true }).click()
  await expect(page).toHaveURL(/\/hosts\?folder_id=\d+$/)

  await page.keyboard.press('Control+k')
  await box.fill('annex')
  await expect(option.filter({ hasText: /^annex-dist-01/ }).first()).toBeVisible()
  await option.filter({ hasText: /^Annex Site$/ }).click()
  await expect(page).toHaveURL(/\/hosts\?folder_id=\d+$/)

  await page.getByRole('button', { name: 'Search', exact: true }).click()
  await box.fill('audit')
  await expect(option.first()).toContainText('Audit log')
  await box.fill('puase a host')
  await expect(option.filter({ hasText: 'Hosts' }).first()).toBeVisible()
  await box.fill('zzzz')
  await expect(page.getByText('Nothing found for “zzzz”.')).toBeVisible()
  await box.press('Escape')
  await expect(box).toBeHidden()

  // Typing a slash in a field is just that.
  await page.getByRole('searchbox').fill('')
  await page.getByRole('searchbox').press('/')
  await expect(box).toBeHidden()
})

test('the overview shows what is wrong and leads there', async ({ page }) => {
  await page.goto('/')
  await expect(page.getByText(/hosts? (is|are) not up, and \d+ services? (is|are) in trouble\./)).toBeVisible()
  // The demo has one user: two of three steps are done.
  const start = page.getByRole('region', { name: 'Getting started' })
  await expect(start).toContainText('of 3 done')
  await expect(page.getByRole('list', { name: 'Services in trouble' }).getByRole('listitem').first()).toContainText('CRIT')
  await page.getByRole('list', { name: 'Hosts that are not up' }).getByRole('link', { name: 'annex-dist-01' }).click()
  await expect(page.getByRole('heading', { name: 'annex-dist-01', level: 1 })).toBeVisible()
  await page.goto('/')
  await page.getByRole('region', { name: 'Services in trouble' }).getByRole('link', { name: 'Show in the list' }).click()
  await expect(page).toHaveURL('/services?state=critical,warning,unknown')

  await page.goto('/')
  await start.getByRole('button', { name: 'Hide' }).click()
  await expect(start).toBeHidden()
  await page.reload()
  await expect(page.getByRole('list', { name: 'Services in trouble' })).toBeVisible()
  await expect(start).toBeHidden()
})
