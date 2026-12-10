import { render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { beforeAll, describe, expect, it, vi } from "vitest";
import i18n from "../../src/i18n";
import { ServerMonitorPage } from "../../src/pages/server-monitor";

const mocks = vi.hoisted(() => ({
  monitorRequest: vi.fn(() => new Promise(() => undefined)),
}));

vi.mock("@/runtime/forge-client", () => ({
  adminApi: {
    monitor: mocks.monitorRequest,
    ready: () => new Promise(() => undefined),
  },
}));

function stubMatchMedia() {
  Object.defineProperty(window, "matchMedia", {
    configurable: true,
    writable: true,
    value: (query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addListener: () => undefined,
      removeListener: () => undefined,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
      dispatchEvent: () => false,
    }),
  });
}

describe("ServerMonitorPage data states", () => {
  beforeAll(async () => {
    stubMatchMedia();
    await i18n.changeLanguage("zh-CN");
  });

  it("shows a page-shaped skeleton instead of zeroed runtime facts", async () => {
    render(
      <QueryClientProvider client={new QueryClient()}>
        <I18nextProvider i18n={i18n}>
          <ConfigProvider>
            <App>
              <ServerMonitorPage />
            </App>
          </ConfigProvider>
        </I18nextProvider>
      </QueryClientProvider>,
    );

    await waitFor(() => expect(mocks.monitorRequest).toHaveBeenCalled());
    expect(document.querySelector(".fa-page-skeleton")).toBeTruthy();
    expect(screen.queryByText("0.0")).toBeNull();
    expect(screen.queryByText(i18n.t("server.noDisks"))).toBeNull();
  });
});
