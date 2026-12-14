/**
 * Task 31: non-CRUD destructive actions must be permission-gated in source
 * (same codes the backend enforces), not only via 403 toasts.
 */
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";

const WEB_SRC = resolve(import.meta.dirname, "../../src");

const GATES: {
  id: string;
  path: string;
  needles: string[];
}[] = [
  {
    id: "files",
    path: "modules/ops/files/page.tsx",
    needles: [
      'hasPermission(permissions, "storage", "upload")',
      'hasPermission(permissions, "storage", "delete")',
      "allowUpload",
      "allowDelete",
    ],
  },
  {
    id: "sessions",
    path: "modules/monitor/sessions/page.tsx",
    needles: [
      'hasPermission(permissions, "system.session", "kick")',
      "allowKick",
    ],
  },
  {
    id: "jobs",
    path: "modules/ops/jobs/page.tsx",
    needles: [
      'hasPermission(permissions, "task", "enqueue")',
      'hasPermission(permissions, "task", "schedule")',
      "allowEnqueue",
      "allowSchedule",
    ],
  },
  {
    id: "mall",
    path: "modules/biz/mall/OrdersTab.tsx",
    needles: [
      'can(permissions, "mall.order.manage")',
      'can(permissions, "mall.refund.manage")',
      "canManage",
      "canRefund",
    ],
  },
  {
    id: "orders",
    path: "modules/biz/orders/page.tsx",
    needles: [
      'hasPermission(permissions, "orders", "mark_paid")',
      'hasPermission(permissions, "orders", "cancel")',
    ],
  },
];

describe("permission-gated action matrix", () => {
  for (const gate of GATES) {
    it(`${gate.id} gates destructive actions with hasPermission`, () => {
      const src = readFileSync(resolve(WEB_SRC, gate.path), "utf8");
      for (const needle of gate.needles) {
        expect(src, `${gate.id} missing ${needle}`).toContain(needle);
      }
    });
  }
});
