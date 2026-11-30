/* eslint-disable react-refresh/only-export-components */
import React, { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { App as AntdApp, ConfigProvider } from "antd";
import enUS from "antd/locale/en_US";
import zhCN from "antd/locale/zh_CN";
import dayjs from "dayjs";
import "dayjs/locale/en";
import "dayjs/locale/zh-cn";
import App from "./App";
import i18n from "./i18n";
import "./styles.css";

function LocaleShell({ children }: { children: React.ReactNode }) {
  const [lng, setLng] = useState(i18n.language);

  useEffect(() => {
    const apply = (l: string) => {
      setLng(l);
      dayjs.locale(l.startsWith("zh") ? "zh-cn" : "en");
      document.documentElement.lang = l;
    };
    i18n.on("languageChanged", apply);
    apply(i18n.language);
    return () => {
      i18n.off("languageChanged", apply);
    };
  }, []);

  return (
    <ConfigProvider
      locale={lng.startsWith("zh") ? zhCN : enUS}
      theme={{
        token: {
          colorPrimary: "#1677ff",
          borderRadius: 6,
          fontFamily:
            '"Segoe UI", "PingFang SC", "Microsoft YaHei", system-ui, sans-serif',
        },
      }}
    >
      <AntdApp>{children}</AntdApp>
    </ConfigProvider>
  );
}

createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <LocaleShell>
      <App />
    </LocaleShell>
  </React.StrictMode>,
);
