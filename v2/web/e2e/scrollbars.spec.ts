import { expect, test } from './test'

// Runs in Chromium and Firefox. A short window, so the menu and the page scroll.
test.use({ viewport: { width: 1440, height: 500 } })

for (const theme of ['dark', 'light'] as const) {
  test(`scrollbars are slim, with nothing behind the bar, in the ${theme} theme`, async ({ page, browserName }) => {
    await page.goto('/')
    await expect(page.getByRole('heading', { level: 1 }).first()).toBeVisible()
    await page.evaluate((name) => document.documentElement.setAttribute('data-theme', name), theme)
    const styles = await page.evaluate(() =>
      [...document.querySelectorAll('*')]
        .filter((box) => /auto|scroll/.test(getComputedStyle(box).overflowY) && box.scrollHeight > box.clientHeight)
        .map((box) => `${getComputedStyle(box).scrollbarWidth} ${getComputedStyle(box).scrollbarColor}`),
    )
    expect(styles.length).toBeGreaterThan(1)
    const bar = theme === 'dark' ? 'rgb(71, 85, 105)' : 'rgb(148, 163, 184)'
    // Without a window, Playwright's Firefox hides every scrollbar with a
    // style of its own, so there only the colors can be checked.
    const width = browserName === 'firefox' ? 'none' : 'thin'
    expect(new Set(styles)).toEqual(new Set([`${width} ${bar} rgba(0, 0, 0, 0)`]))
  })
}
