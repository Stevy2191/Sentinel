import { expect, test } from './test'

test('phones get a home screen icon', async ({ page, request }) => {
  await page.goto('/')
  const href = (rel: string) => page.locator(`link[rel="${rel}"]`).getAttribute('href')
  const manifest = await request.get((await href('manifest')) ?? '')
  expect(manifest.headers()['content-type']).toContain('application/manifest+json')
  const { icons } = (await manifest.json()) as { icons: { src: string; sizes: string; purpose: string }[] }
  expect(icons.map((i) => i.purpose)).toContain('maskable')
  for (const { src, sizes } of [...icons, { src: (await href('apple-touch-icon')) ?? '', sizes: '180x180' }]) {
    // Loaded by the page itself, so its Content-Security-Policy counts too.
    const size = await page.evaluate(async (url) => {
      const img = new Image()
      img.src = url
      await img.decode()
      return `${img.naturalWidth}x${img.naturalHeight}`
    }, src)
    expect(size, src).toBe(sizes)
  }
})
