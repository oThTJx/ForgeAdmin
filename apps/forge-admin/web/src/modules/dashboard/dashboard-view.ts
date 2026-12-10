import type { DashboardStats } from "@/core/platform/types";

export function dashboardViewData(stats: DashboardStats) {
  return {
    stats,
    roleData: stats.role_distribution,
    trend: stats.login_trend.map((point) => {
      const date = new Date(point.day_unix * 86_400_000);
      return {
        label: `${date.getUTCMonth() + 1}/${date.getUTCDate()}`,
        success: point.success,
        failed: point.failed,
      };
    }),
    recent: [...stats.recent_logins]
      .sort((a, b) => (b.at_unix ?? 0) - (a.at_unix ?? 0))
      .slice(0, 8),
  };
}
