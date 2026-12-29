import { defineConfig, devices } from '@playwright/test'

// The built website in a browser. Build it first: `npm run site`.
export default defineConfig({
  testDir: '.',
  testMatch: '*.spec.ts',
  outputDir: '../test-results/site',
  forbidOnly: Boolean(process.env.CI),
  fullyParallel: true,
  timeout: 20_000,
  use: {
    ...devices['Desktop Chrome'],
    baseURL: 'http://127.0.0.1:3198/Sentinel/',
    actionTimeout: 5_000,
    launchOptions: { executablePath: process.env.SENTINEL_E2E_CHROMIUM || undefined },
  },
  webServer: { command: 'npm run site:preview', cwd: '..', url: 'http://127.0.0.1:3198/Sentinel/', reuseExistingServer: !process.env.CI },
})
