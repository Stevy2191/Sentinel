import { defineConfig, devices } from '@playwright/test'
import { ADMIN_STATE, BASE_URL } from './e2e/seed'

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
  projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'], viewport: { width: 1440, height: 900 } } }],
  webServer: {
    command: '../scripts/demo.sh --no-seed',
    url: `${BASE_URL}/health`,
    timeout: 15 * 60_000,
    reuseExistingServer: !process.env.CI,
    gracefulShutdown: { signal: 'SIGTERM', timeout: 15_000 },
  },
})
