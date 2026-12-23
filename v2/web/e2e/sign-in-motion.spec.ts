import { expect, test, type Page } from '@playwright/test'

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

async function twoPictures(page: Page) {
  await page.goto('/login')
  await expect(page.getByLabel('Username')).toBeFocused()
  // By now two or three orbs are on their way.
  await page.waitForTimeout(5_000)
  const before = await page.screenshot()
  await page.waitForTimeout(700)
  const after = await page.screenshot()
  await test.info().attach('sign-in', { body: after, contentType: 'image/png' })
  return changed(page, before, after)
}

test('orbs travel along the lines', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  expect(await twoPictures(page)).toBeGreaterThan(300)
})

test('nothing moves when the device asks for less motion', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' })
  expect(await twoPictures(page)).toBe(0)
})
