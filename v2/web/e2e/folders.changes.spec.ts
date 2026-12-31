import { expect, test } from './test'

test('a folder is added, given settings and tags, moved and deleted', async ({ page }) => {
  await page.goto('/config/folders')
  const tree = page.getByRole('navigation', { name: 'Folders' })
  const dialog = page.getByRole('dialog')
  const settings = page.getByRole('table', { name: 'Settings' })
  await tree.getByRole('link', { name: /^HQ/ }).click()
  await expect(page.getByText('100 Main Street')).toBeVisible()

  await page.getByRole('button', { name: '+ Folder' }).click()
  await expect(dialog.getByLabel('Site', { exact: true })).toHaveValue(/\d+/)
  await dialog.getByRole('textbox', { name: 'Name' }).fill('Server / room')
  await dialog.getByRole('button', { name: 'Add folder' }).click()
  await expect(dialog.getByRole('textbox', { name: 'Name' })).toHaveAttribute('aria-invalid', 'true')
  await dialog.getByRole('textbox', { name: 'Name' }).fill('Server room')
  await dialog.getByRole('button', { name: 'Add folder' }).click()
  await expect(page.getByRole('heading', { name: 'HQ / Server room' })).toBeVisible()
  await expect(tree.getByRole('link', { name: /^Server room/ })).toHaveAttribute('aria-current', 'true')

  // Set on the site, seen in the folder below, changed there.
  await tree.getByRole('link', { name: /^HQ/ }).click()
  await page.getByRole('button', { name: 'Change Time zone' }).click()
  await dialog.getByLabel('Time zone').selectOption('America/Denver')
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(settings.getByRole('row', { name: /^Time zone/ })).toContainText('set here')
  await page.getByRole('button', { name: 'Change tags' }).click()
  await dialog.getByLabel('Environment').selectOption({ index: 1 })
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(settings.getByRole('row', { name: /^Tags/ })).toContainText('set here')
  await tree.getByRole('link', { name: /^Server room/ }).click()
  await expect(settings.getByRole('row', { name: /^Time zone/ })).toContainText('inherited from HQ')
  await expect(settings.getByRole('row', { name: /^Tags/ })).toContainText('inherited from HQ')
  await page.getByRole('button', { name: 'Change Check every' }).click()
  await dialog.getByLabel('Check every').fill('300')
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(settings.getByRole('row', { name: /^Check every/ })).toContainText(/5 min\s*set here/)

  await page.getByRole('button', { name: 'Move' }).click()
  await dialog.getByLabel('Site', { exact: true }).selectOption({ label: 'Annex' })
  await dialog.getByRole('button', { name: 'Move' }).click()
  await expect(page.getByRole('heading', { name: 'Annex / Server room' })).toBeVisible()
  await expect(settings.getByRole('row', { name: /^Time zone/ })).toContainText('inherited from All hosts')

  await page.getByRole('button', { name: 'Edit' }).click()
  await dialog.getByLabel('This is a site').check()
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(dialog.getByRole('alert')).toContainText('A site cannot be inside another site.')
  await dialog.getByRole('button', { name: 'Cancel' }).click()

  await page.getByRole('button', { name: 'Delete' }).click()
  await dialog.getByRole('button', { name: 'Delete folder' }).click()
  await expect(page.getByRole('heading', { name: 'Annex', exact: true })).toBeVisible()
  await expect(tree.getByRole('link', { name: /^Server room/ })).toBeHidden()

  // Put HQ back the way it was.
  await tree.getByRole('link', { name: /^HQ/ }).click()
  await page.getByRole('button', { name: 'Change Time zone' }).click()
  await dialog.getByRole('button', { name: 'Use the inherited value' }).click()
  await expect(settings.getByRole('row', { name: /^Time zone/ })).toContainText('inherited from All hosts')
  await page.getByRole('button', { name: 'Change tags' }).click()
  await dialog.getByLabel('Environment').selectOption({ label: 'Not set here' })
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(settings.getByRole('row', { name: /^Tags/ })).not.toContainText('Environment')
})

test('a host goes into a folder of the site that is picked', async ({ page }) => {
  const make = async (path: string, data: object) => {
    const res = await page.request.post(`/api/v2${path}`, { data })
    expect(res.ok(), await res.text()).toBe(true)
    return ((await res.json()) as { id: number }).id
  }
  const place = { address: null, latitude: null, longitude: null, networks: [] }
  const depot = await make('/folders', { parent_id: 1, name: 'Picker depot', site: place })
  const floor = await make('/folders', { parent_id: depot, name: 'Floor 2', site: null })
  const closet = await make('/folders', { parent_id: floor, name: 'Closet', site: null })
  const bare = await make('/folders', { parent_id: 1, name: 'Picker garage', site: place })

  await page.goto('/config/hosts/new?what=device')
  const site = page.getByLabel('Site', { exact: true })
  const folder = page.getByLabel('Folder', { exact: true })
  await expect(site.locator('option').first()).toHaveText('No site')
  await expect(site).not.toContainText('Floor 2')
  await site.selectOption('Picker depot')
  await expect(folder.locator('option')).toHaveText(['Directly in Picker depot', 'Floor 2', 'Floor 2 / Closet'])
  await folder.selectOption('Floor 2 / Closet')
  await expect(site.locator('option:checked')).toHaveText('Picker depot')
  // Another site starts at its top, and one without folders has nothing more to pick.
  await site.selectOption('Picker garage')
  await expect(folder).toBeHidden()
  await site.selectOption('Picker depot')
  await expect(folder).toHaveValue(String(depot))

  // A link that names a folder shows both.
  await page.goto(`/config/hosts/new?what=device&folder=${closet}`)
  await expect(site.locator('option:checked')).toHaveText('Picker depot')
  await expect(folder).toHaveValue(String(closet))
  for (const id of [bare, closet, floor, depot]) expect((await page.request.delete(`/api/v2/folders/${id}`)).ok()).toBe(true)
})

test('a site is deleted with its folders, once nothing is in the way', async ({ page }) => {
  const make = async (path: string, data: object) => {
    const res = await page.request.post(`/api/v2${path}`, { data })
    expect(res.ok(), await res.text()).toBe(true)
    return ((await res.json()) as { id: number }).id
  }
  const site = await make('/folders', { parent_id: 1, name: 'Old depot', site: {} })
  const servers = await make('/folders', { parent_id: site, name: 'Servers' })
  await make('/folders', { parent_id: servers, name: 'Backup' })
  const host = await make('/hosts', { folder_id: servers, name: 'old-depot-01', address: '10.20.90.5' })

  await page.goto(`/config/folders?folder=${site}`)
  const dialog = page.getByRole('dialog')
  const open = page.getByRole('button', { name: 'Delete', exact: true })
  await open.click()
  await expect(dialog.getByRole('heading')).toHaveText('Old depot cannot be deleted yet')
  await expect(dialog.getByRole('listitem')).toContainText('1 host is inside')
  await expect(dialog.getByRole('link', { name: 'See hosts' })).toHaveAttribute('href', `/hosts?folder_id=${site}`)
  await expect(dialog.getByRole('button', { name: /^Delete/ })).toHaveCount(0)
  await dialog.getByRole('button', { name: 'Close' }).click()

  expect((await page.request.delete(`/api/v2/hosts/${host}`)).ok()).toBe(true)
  await open.click()
  await expect(dialog.getByRole('list', { name: 'Folders inside' }).getByRole('listitem')).toHaveText(['Servers', 'Servers / Backup'])
  // A folder that came meanwhile is not deleted unseen.
  await make('/folders', { parent_id: site, name: 'Cameras' })
  await dialog.getByRole('button', { name: 'Delete site and 2 folders' }).click()
  await expect(dialog.getByRole('alert')).toContainText('Another folder is inside it now')
  await dialog.getByRole('button', { name: 'Delete site and 3 folders' }).click()
  await expect(page.getByRole('heading', { name: 'All hosts' })).toBeVisible()
  await expect(page.getByRole('navigation', { name: 'Folders' }).getByRole('link', { name: /^Old depot/ })).toBeHidden()
})

test('the address of a site is searched, and fills in the position', async ({ page }) => {
  // No test asks OpenStreetMap: the answer is made up here.
  const asked: string[] = []
  await page.route('**/api/v2/maps/address-search', async (route) => {
    if (route.request().method() === 'GET') return route.fulfill({ json: { service: 'openstreetmap' } })
    const { address } = route.request().postDataJSON() as { address: string }
    asked.push(address)
    const place = (label: string, exact: boolean) => ({ label, address: '100 Main Street, Springfield, TX 77001', exact, latitude: 29.76, longitude: -95.36 })
    return route.fulfill({ json: address === 'Nowhere' ? [] : [place('100, Main Street, Springfield, Texas, 77001, United States', true), { ...place('Main Street, Springfield, Texas, United States', false), latitude: 29.5 }] })
  })
  await page.goto('/config/folders')
  await page.getByRole('button', { name: '+ Site' }).click()
  const dialog = page.getByRole('dialog')
  const address = dialog.getByRole('textbox', { name: 'Address' })
  const search = dialog.getByRole('button', { name: 'Search for this address' })
  const places = dialog.getByRole('list', { name: 'Places found' })
  await expect(search).toBeDisabled()
  await address.fill('Nowhere')
  expect(asked).toEqual([])
  await search.click()
  await expect(dialog.getByRole('status')).toContainText('Nothing was found')

  await address.fill('100 main st')
  await search.click()
  await expect(places.getByRole('button')).toHaveCount(2)
  await expect(dialog.getByRole('link', { name: '© OpenStreetMap contributors' })).toBeVisible()
  await places.getByRole('button', { name: /^Main Street/ }).click()
  await expect(address).toHaveValue('100 main st')
  await expect(dialog.getByRole('status')).toContainText('not the number')
  await expect(dialog.getByRole('textbox', { name: 'Latitude' })).toHaveValue('29.5')

  await search.click()
  await places.getByRole('button', { name: /^100, Main Street/ }).click()
  await expect(places).toBeHidden()
  await expect(address).toHaveValue('100 Main Street, Springfield, TX 77001')
  await expect(dialog.getByRole('textbox', { name: 'Latitude' })).toHaveValue('29.76')
  await expect(dialog.getByRole('textbox', { name: 'Longitude' })).toHaveValue('-95.36')
})
