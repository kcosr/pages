import { defineConfig } from '@playwright/test'

export default defineConfig({
  testDir: './test',
  testMatch: '**/*.spec.ts',
  use: { browserName: 'chromium', viewport: { width: 1200, height: 760 }, reducedMotion: 'reduce' },
  workers: 1,
  timeout: 20000,
})
