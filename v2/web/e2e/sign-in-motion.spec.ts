import { expect, test, type Locator, type Page } from '@playwright/test'

// Runs in Chromium and Firefox, on a large desktop window. No sign-in needed.
test.use({ storageState: { cookies: [], origins: [] }, viewport: { width: 2560, height: 1440 } })

/** How many pixels clearly changed between two pictures of the page. */
async function changed(page: Page, before: Buffer, after: Buffer) {
  const blank = await page.context().newPage()
  const count = await blank.evaluate(
    async (pictures) => {
      const [a, b] = await Promise.all(
        pictures.map(async (base64) => {
          const image = await createImageBitmap(new Blob([Uint8Array.from(atob(base64), (c) => c.charCodeAt(0))]))
          const context = new OffscreenCanvas(image.width, image.height).getContext('2d')
          context?.drawImage(image, 0, 0)
          return context?.getImageData(0, 0, image.width, image.height).data
        }),
      )
      if (!a || !b) throw new Error('no canvas')
      let pixels = 0
      for (let i = 0; i < a.length; i += 4) if ([0, 1, 2].some((c) => Math.abs((a[i + c] ?? 0) - (b[i + c] ?? 0)) > 60)) pixels++
      return pixels
    },
    [before.toString('base64'), after.toString('base64')],
  )
  await blank.close()
  return count
}

const eye = (page: Page) => page.getByTestId('watching-eye')

/** How much of the page moves, or with `only` how much of that part. `mask` covers parts up. */
async function twoPictures(page: Page, { only, mask }: { only?: Locator; mask?: Locator[] } = {}) {
  const picture = () => (only ? only.screenshot() : page.screenshot({ mask }))
  await page.goto('/login')
  await expect(page.getByLabel('Username')).toBeFocused()
  // By now two or three orbs are on their way.
  await page.waitForTimeout(5_000)
  const before = await picture()
  await page.waitForTimeout(700)
  const after = await picture()
  await test.info().attach('sign-in', { body: after, contentType: 'image/png' })
  return changed(page, before, after)
}

test('orbs travel along the lines', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  expect(await twoPictures(page, { mask: [eye(page)] })).toBeGreaterThan(300)
})

test('the eye burns', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  expect(await twoPictures(page, { only: eye(page) })).toBeGreaterThan(300)
})

test('the eye looks around', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await page.goto('/login')
  const iris = eye(page).locator('.watching-eye-gaze')
  const left = async () => (await iris.boundingBox())?.x ?? 0
  const first = await left()
  // It crosses from the left to the right about 3 seconds in.
  await expect.poll(async () => Math.abs((await left()) - first), { timeout: 10_000 }).toBeGreaterThan(4)
})

test('nothing moves when the device asks for less motion', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' })
  expect(await twoPictures(page)).toBe(0)
})

test('the eye reacts to signing in', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await page.route('**/api/v2/auth/sign-in', (r) => r.fulfill({ status: 401, json: { error: { code: 'unauthorized', message: 'Wrong username or password.' } } }))
  await page.goto('/login')
  // It only sees what happens once it is awake.
  await expect(eye(page)).toHaveAttribute('data-alive', 'true')
  const mood = (name: string) => expect(eye(page)).toHaveAttribute('data-mood', name)
  const password = page.getByLabel('Password', { exact: true })

  await page.getByLabel('Username').pressSequentially('alex')
  await mood('read')
  await password.fill('a wrong one')
  await mood('shut')
  await page.getByRole('button', { name: 'Show the password' }).click()
  await mood('peek')
  await page.getByRole('button', { name: 'Hide the password' }).click()
  await mood('shut')
  for (const reaction of ['wrong', 'wrong', 'roll']) {
    await password.fill('a wrong one')
    await mood('shut')
    await password.press('Enter')
    await mood(reaction)
    await expect(eye(page).locator('.watching-eye-gaze')).toHaveCSS('animation-name', reaction === 'wrong' ? 'watching-eye-no' : 'watching-eye-roll')
  }
  // It keeps its eye shut again while the password is typed.
  await mood('shut')
})

test('the eye wakes to what is typed already', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  let answer = () => {}
  const typed = new Promise<void>((done) => (answer = done))
  await page.route('**/api/v2/auth/options', async (r) => {
    await typed
    await r.fulfill({ json: { microsoft: false, eye: true } })
  })
  await page.goto('/login')
  await page.getByLabel('Password', { exact: true }).fill('something')
  answer()
  await expect(eye(page)).toHaveAttribute('data-mood', 'shut')
})

test('the eye stands still when its setting is off', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await page.route('**/api/v2/auth/options', (r) => r.fulfill({ json: { microsoft: false, eye: false } }))
  await page.goto('/login')
  await page.getByLabel('Password', { exact: true }).fill('something')
  await page.waitForTimeout(300)
  await expect(eye(page)).not.toHaveAttribute('data-mood')
  const before = await eye(page).screenshot()
  await page.waitForTimeout(700)
  expect(await changed(page, before, await eye(page).screenshot())).toBe(0)
})

test('the eye falls asleep and wakes up', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await page.clock.install()
  await page.goto('/login')
  // Its minute starts when the server has said that it is alive.
  await expect(eye(page)).toHaveAttribute('data-alive')
  await page.clock.fastForward(61_000)
  await expect(eye(page)).toHaveAttribute('data-mood', 'asleep')
  await page.mouse.move(200, 200)
  await expect(eye(page)).toHaveAttribute('data-mood', 'startled')
})
