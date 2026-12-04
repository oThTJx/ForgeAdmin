/* eslint-disable react-refresh/only-export-components */
import React, { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { App as AntdApp, ConfigProvider, theme as antdTheme } from "antd";
import enUS from "antd/locale/en_US";
import zhCN from "antd/locale/zh_CN";
import dayjs from "dayjs";
import "dayjs/locale/en";
import "dayjs/locale/zh-cn";
import App from "./App";
import i18n from "./i18n";
import { ThemeProvider, useThemeSettings } from "./theme-context";
import "./styles.css";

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

  useEffect(() => {
    document.documentElement.style.setProperty("--fa-primary", settings.primary);
    document.documentElement.style.setProperty("--fa-primary-soft", `${settings.primary}1f`);
  }, [settings.primary]);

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
          colorPrimary: settings.primary,
          colorLink: settings.primary,
          borderRadius: 8,
          fontFamily:
            '"Segoe UI", "PingFang SC", "Microsoft YaHei", system-ui, sans-serif',
        },
        components: {
          Card: { borderRadiusLG: 16 },
          Button: { borderRadius: 8 },
          Segmented: { borderRadius: 8 },
          Table: { headerBg: effectiveDark ? "#151b28" : "#f8fafc" },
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
