import React from "react";
import { createRoot } from "react-dom/client";
import { ConfigProvider } from "antd";
import zhCN from "antd/locale/zh_CN";
import App from "./App";
import "./styles.css";

createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <ConfigProvider
      locale={zhCN}
      theme={{
      token: {
            // Ant Design Pro default-ish primary (enterprise blue), not handmade green.
            colorPrimary: "#1677ff",
            borderRadius: 6,
            fontFamily:
              '"Segoe UI", "PingFang SC", "Microsoft YaHei", system-ui, sans-serif',
          },
      }}
    >
      <App />
    </ConfigProvider>
  </React.StrictMode>,
);
