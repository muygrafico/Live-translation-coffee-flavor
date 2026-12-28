// The macOS end-to-end suite: `npm run test:e2e:mac`. Playwright is only the runner here; the
// app is driven over WebDriver (`app.ts`). One worker, because one app owns the port.
import { defineConfig } from '@playwright/test';

export default defineConfig({
	testDir: '.',
	testMatch: '*.spec.ts',
	workers: 1,
	timeout: 180_000,
	reporter: [['list']]
});
