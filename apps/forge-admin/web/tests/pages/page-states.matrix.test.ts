/**
 * Task 31: every operator page must wire empty / error(+retry) states.
 * Static source matrix — avoids mounting every page under Vitest.
 */
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";

const WEB_SRC = resolve(import.meta.dirname, "../../src");

/** Non-CRUD pages that own their own list/table UX (not CrudPage). */
const OPERATOR_PAGES: { id: string; path: string }[] = [
  { id: "files", path: "modules/ops/files/page.tsx" },
  { id: "jobs", path: "modules/ops/jobs/page.tsx" },
  { id: "sessions", path: "modules/monitor/sessions/page.tsx" },
  { id: "audit", path: "modules/monitor/audit/page.tsx" },
  { id: "login-logs", path: "modules/monitor/login-logs/page.tsx" },
  { id: "members", path: "modules/member/users/page.tsx" },
  { id: "server-monitor", path: "modules/monitor/server/page.tsx" },
  { id: "dicts", path: "modules/system/dicts/page.tsx" },
  { id: "messaging-campaigns", path: "modules/ops/messaging/campaigns/page.tsx" },
  { id: "messaging-inbox", path: "modules/ops/messaging/inbox/page.tsx" },
  { id: "messaging-deliveries", path: "modules/ops/messaging/deliveries/page.tsx" },
  { id: "runs", path: "modules/ops/runs/page.tsx" },
  { id: "crud-page", path: "pages/crud-page.tsx" },
];

describe("page states matrix", () => {
  for (const page of OPERATOR_PAGES) {
    it(`${page.id} uses AdminState with error/retry or empty tone`, () => {
      const src = readFileSync(resolve(WEB_SRC, page.path), "utf8");
      expect(src, `${page.id} must import AdminState`).toMatch(/AdminState/);
      expect(
        src.includes('tone="error"') || src.includes("tone: \"error\""),
        `${page.id} must render an error AdminState`,
      ).toBe(true);
      expect(
        src.includes("common.retry") || src.includes("states.retry") || src.includes("onClick={() => void load"),
        `${page.id} must offer retry after load failure`,
      ).toBe(true);
      expect(
        /loading/.test(src) || src.includes("request={") || src.includes("actionRef"),
        `${page.id} must track loading (state or ProTable request)`,
      ).toBe(true);
    });
  }
});
