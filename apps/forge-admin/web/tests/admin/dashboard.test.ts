import { describe, expect, it } from "vitest";
import { dashboardViewData } from "../../src/modules/dashboard/dashboard-view";
import type { DashboardStats } from "@/core/platform/types";

describe("dashboard view data", () => {
  it("keeps complete aggregate distributions and recent rows", () => {
    const stats: DashboardStats = {
      users: 205,
      roles: 2,
      menus: 21,
      sessions: 7,
      login_today: 120,
      login_logs: 201,
      login_trend: [
        { day_unix: 1, success: 120, failed: 0 },
        { day_unix: 2, success: 0, failed: 30 },
        { day_unix: 3, success: 51, failed: 0 },
      ],
      role_distribution: [
        { id: "ops", name: "Operations", value: 200 },
        { id: "sales", name: "Sales", value: 5 },
      ],
      recent_logins: Array.from({ length: 8 }, (_, index) => ({
        id: `login-${index}`,
        username: `user-${index}`,
        user_id: `u-${index}`,
        success: true,
        message: "ok",
        at_unix: 100 - index,
        entry: "admin",
      })),
    };

    const view = dashboardViewData(stats);
    expect(view.roleData.reduce((sum, row) => sum + row.value, 0)).toBe(205);
    expect(view.trend.reduce((sum, row) => sum + row.success + row.failed, 0)).toBe(201);
    expect(view.recent).toHaveLength(8);
  });
});
