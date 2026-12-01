import type { GlobalThemeOverrides } from "naive-ui";

export const themeOverrides: GlobalThemeOverrides = {
  common: {
    primaryColor: "#18a058",
    primaryColorHover: "#36ad6a",
    primaryColorPressed: "#0c7a43",
    primaryColorSuppl: "#36ad6a",
    borderRadius: "10px",
    borderRadiusSmall: "8px",
    fontFamily: '"Inter", "Segoe UI", "PingFang SC", "Microsoft YaHei", system-ui, sans-serif',
  },
  Card: {
    borderRadius: "16px",
  },
  Button: {
    borderRadiusMedium: "8px",
  },
  DataTable: {
    thFontWeight: "600",
    thTextColor: "var(--sb-muted)",
  },
  Layout: {
    color: "var(--sb-bg)",
    siderColor: "var(--sb-card)",
    headerColor: "var(--sb-card)",
  },
  Menu: {
    itemBorderRadius: "10px",
  },
};
