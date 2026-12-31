import { defineConfig, devices } from '@playwright/test'
import { ADMIN_STATE, BASE_URL, SETUP_PORT, SETUP_STATE } from './e2e/seed'

const BROWSER = { ...devices['Desktop Chrome'], viewport: { width: 1440, height: 900 } }

// Smoke tests of every page against the demo server (scripts/demo.sh).
// Build the web app first: the server serves web/dist.
export default defineConfig({
  testDir: 'e2e',
  globalSetup: './e2e/global-setup.ts',
  forbidOnly: Boolean(process.env.CI),
  retries: 0,
  fullyParallel: true,
  workers: 3,
  timeout: 20_000,
  reporter: process.env.CI ? [['list'], ['html', { open: 'never' }]] : 'list',
  use: {
    baseURL: BASE_URL,
    storageState: ADMIN_STATE,
    actionTimeout: 5_000,
    trace: 'retain-on-failure',
    launchOptions: { executablePath: process.env.SENTINEL_E2E_CHROMIUM || undefined },
  },
  projects: [
    { name: 'chromium', testIgnore: ['**/*.changes.spec.ts', '**/*.last.spec.ts'], use: BROWSER },
    // The sign-in page's background, the scrollbars, columns that are dragged and how wide words are on
    // the map: browsers differ on them.
    // One at a time: several Firefoxes starting at once can hang on their
    // first page in CI.
    {
      name: 'firefox',
      workers: 1,
      testMatch: ['**/sign-in-motion.spec.ts', '**/scrollbars.spec.ts', '**/column-widths.spec.ts', '**/map-drawn.spec.ts'],
      use: { ...devices['Desktop Firefox'], launchOptions: {} },
    },
    // Tests that add hosts or services go last: others count them.
    { name: 'changes', testMatch: '**/*.changes.spec.ts', dependencies: ['chromium'], use: BROWSER },
    // Going back to an earlier version undoes what other tests are doing, and
    // a change elsewhere stops what waits from going live: one at a time.
    { name: 'last', workers: 1, testMatch: '**/*.last.spec.ts', dependencies: ['changes'], use: BROWSER },
  ],
  webServer: [
    {
      command: '../scripts/demo.sh --no-seed',
      url: `${BASE_URL}/health`,
      timeout: 15 * 60_000,
      reuseExistingServer: !process.env.CI,
      gracefulShutdown: { signal: 'SIGTERM', timeout: 15_000 },
    },
    // An empty one for first-run setup, which works only once per database.
    {
      command: '../scripts/demo.sh --no-seed',
      env: { SENTINEL_DEMO_PORT: String(SETUP_PORT), SENTINEL_DEMO_STATE: SETUP_STATE },
      url: `http://127.0.0.1:${SETUP_PORT}/health`,
      timeout: 15 * 60_000,
      reuseExistingServer: false,
      gracefulShutdown: { signal: 'SIGTERM', timeout: 15_000 },
    },
  ],
})
