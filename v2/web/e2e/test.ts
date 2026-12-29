import { test as base } from '@playwright/test'

export { expect } from '@playwright/test'

/** The tests share one demo user and run side by side, so each keeps its own
 * preferences: saving them stops here, not at the server. The profile test
 * covers the real thing on the other server. Jokes are off, since they come
 * at random; easter-eggs.spec.ts turns them on. */
export const test = base.extend({
  page: async ({ page }, run) => {
    let prefs: Record<string, unknown> = {}
    await page.route('**/api/v2/auth/me', async (route) => {
      try {
        const res = await route.fetch()
        const me = (await res.json()) as { preferences?: object }
        await route.fulfill({ response: res, json: res.ok() ? { ...me, preferences: { ...me.preferences, fun: false, ...prefs } } : me })
      } catch {
        // The page went elsewhere meanwhile: nobody waits for the answer.
        await route.abort().catch(() => undefined)
      }
    })
    await page.route('**/api/v2/auth/preferences', async (route) => {
      prefs = { ...prefs, ...(route.request().postDataJSON() as object) }
      await route.fulfill({ json: prefs })
    })
    await run(page)
  },
})
