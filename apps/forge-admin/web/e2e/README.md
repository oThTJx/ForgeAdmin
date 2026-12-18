# Browser smoke (Playwright)

```bash
pnpm run test:e2e           # starts Vite on :5180 and runs ./e2e
```

The suite only touches pages that need no backend session: the login shell and
the unknown-route fallback. Playwright pins a browser revision; on a machine
with a different cached build, point at it explicitly:

```bash
# Windows example
set PLAYWRIGHT_CHROMIUM_EXECUTABLE=%LOCALAPPDATA%\ms-playwright\chromium-1200\chrome-win64\chrome.exe
pnpm run test:e2e
```

CI installs the pinned browser instead:

```bash
pnpm exec playwright install --with-deps chromium
pnpm run test:e2e
```
