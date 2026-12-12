import { mergeConfig } from "vite";
import { defineConfig } from "vitest/config";

import viteConfig from "./vite.config.ts";

// React 19 only exports `act` from the development CJS build. Ambient
// NODE_ENV=production (common in agent/CI-adjacent shells) would otherwise make
// every @testing-library/react render throw `React.act is not a function`.
process.env.NODE_ENV = "test";

/**
 * The test run reuses the app's Vite config (alias, React plugin) instead of
 * restating it. Only the test-specific knobs live here, so a change to the
 * build pipeline cannot silently diverge from what the suites run under.
 */
export default mergeConfig(
  viteConfig,
  defineConfig({
    test: {
      environment: "jsdom",
      env: { NODE_ENV: "test" },
      include: ["tests/**/*.{test,spec}.{ts,tsx}"],
      setupFiles: ["tests/setup.ts"],
      // Windows dev boxes with the full stack running collect/execute slowly;
      // jsdom + antd mounts regularly exceed the 5s default under full-suite load.
      testTimeout: 60_000,
    },
  }),
);