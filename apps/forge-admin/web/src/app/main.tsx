/* eslint-disable react-refresh/only-export-components */
import "@ant-design/v5-patch-for-react-19";
import React, { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { App as AntdApp, ConfigProvider, theme as antdTheme } from "antd";
import enUS from "antd/locale/en_US";
import zhCN from "antd/locale/zh_CN";
import dayjs from "dayjs";
import "dayjs/locale/en";
import "dayjs/locale/zh-cn";
import App from "./App";
import i18n from "@/core/i18n";
import { ensureContrast, ensureControlPair } from "@/styles/theme-color";
import { ThemeProvider, useThemeSettings } from "@/runtime/theme-context";
import "@/styles.css";

function LocaleShell({ children }: { children: React.ReactNode }) {
  const [lng, setLng] = useState(i18n.language);
  const { settings, effectiveDark } = useThemeSettings();

  useEffect(() => {
    const apply = (language: string) => {
      setLng(language);
      dayjs.locale(language.startsWith("zh") ? "zh-cn" : "en");
      document.documentElement.lang = language;
    };
    i18n.on("languageChanged", apply);
    apply(i18n.language);
    return () => {
      i18n.off("languageChanged", apply);
    };
  }, []);

  const surfaces = effectiveDark
    ? {
        canvas: "#202529",
        container: "#2b3033",
        border: "#3d4447",
        borderSecondary: "#3d4447",
        text: "#eceae4",
        textSecondary: "#b9b5ac",
        textTertiary: "#96938c",
        tableHeader: "#252b2e",
      }
    : {
        canvas: "#f3efe5",
        container: "#fcf9f2",
        border: "#ddd3c2",
        borderSecondary: "#e8dfcf",
        text: "#252a2b",
        textSecondary: "#64665f",
        textTertiary: "#8b887f",
        tableHeader: "#f7f2e8",
      };
  const brand = ensureContrast(settings.primary, surfaces.canvas);
  const primaryControl = ensureControlPair(brand);

  useEffect(() => {
    document.documentElement.style.setProperty("--fa-brand", brand);
    document.documentElement.style.setProperty("--fa-primary", brand);
    document.documentElement.style.setProperty(
      "--fa-control-bg",
      primaryControl.background,
    );
    document.documentElement.style.setProperty(
      "--fa-control-fg",
      primaryControl.foreground,
    );
    document.documentElement.style.setProperty(
      "--fa-brand-soft",
      `color-mix(in srgb, ${brand} 12%, transparent)`,
    );
    document.documentElement.style.setProperty(
      "--fa-primary-soft",
      `color-mix(in srgb, ${brand} ${effectiveDark ? 22 : 12}%, transparent)`,
    );
  }, [brand, effectiveDark, primaryControl.background, primaryControl.foreground]);

  const algorithm = [
    effectiveDark ? antdTheme.darkAlgorithm : antdTheme.defaultAlgorithm,
    ...(settings.compact ? [antdTheme.compactAlgorithm] : []),
  ];

  return (
    <ConfigProvider
      locale={lng.startsWith("zh") ? zhCN : enUS}
      theme={{
        algorithm,
        token: {
          colorPrimary: brand,
          colorLink: brand,
          colorInfo: brand,
          colorTextLightSolid: primaryControl.foreground,
          borderRadius: 4,
          borderRadiusLG: 8,
          borderRadiusSM: 3,
          controlHeight: settings.compact ? 28 : 32,
          controlHeightLG: settings.compact ? 36 : 40,
          // System-native UI faces avoid a render-blocking external font request.
          fontFamily:
            '"Segoe UI Variable", "Segoe UI", "PingFang SC", "Microsoft YaHei", system-ui, sans-serif',
          fontSize: 14,
          fontSizeSM: 12,
          sizeUnit: 4,
          sizeStep: 4,
          wireframe: false,
          colorBgLayout: surfaces.canvas,
          colorBgContainer: surfaces.container,
          colorBorder: surfaces.border,
          colorBorderSecondary: surfaces.borderSecondary,
          colorText: surfaces.text,
          colorTextSecondary: surfaces.textSecondary,
          colorTextTertiary: surfaces.textTertiary,
        },
        components: {
          Layout: {
            headerHeight: 60,
            siderBg: "transparent",
            bodyBg: "transparent",
            headerBg: "transparent",
          },
          Card: {
            borderRadiusLG: 8,
            paddingLG: 18,
          },
          Button: { borderRadius: 4, primaryShadow: "none" },
          Segmented: { borderRadius: 4 },
          Menu: {
            itemBorderRadius: 4,
            itemMarginInline: 0,
            iconSize: 16,
          },
          Table: {
            headerBg: surfaces.tableHeader,
            cellPaddingBlock: settings.compact ? 8 : 10,
            cellPaddingInline: 12,
          },
          Drawer: { paddingLG: 20 },
          Modal: { borderRadiusLG: 8 },
        },
      }}
    >
      <AntdApp>{children}</AntdApp>
    </ConfigProvider>
  );
}

createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <ThemeProvider>
      <LocaleShell>
        <App />
      </LocaleShell>
    </ThemeProvider>
  </React.StrictMode>,
);
