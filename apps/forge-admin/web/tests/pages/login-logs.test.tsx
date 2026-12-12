import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import LoginLogsPage from "../../src/modules/monitor/login-logs/page";

const listLoginLogs = vi.fn(async ({ page = 1, pageSize = 20 }) => {
  const start = (page - 1) * pageSize;
  return {
    data: Array.from({ length: Math.min(pageSize, 60 - start) }, (_, index) => ({
      id: `log-${start + index + 1}`,
      username: "admin",
      success: true,
      message: "ok",
      entry: "admin",
      at_unix: 1_760_000_000 + start + index,
    })),
    total: 60,
  };
});

vi.mock("@/runtime/forge-client", () => ({
  adminApi: {
    loginLogs: (query: { page?: number; pageSize?: number; q?: string }) =>
      listLoginLogs(query),
  },
}));

function pageTree(queryClient: QueryClient) {
  return (
    <QueryClientProvider client={queryClient}>
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>
            <LoginLogsPage />
          </App>
        </ConfigProvider>
      </I18nextProvider>
    </QueryClientProvider>
  );
}

describe("LoginLogsPage", () => {
  beforeAll(async () => {
    Object.defineProperty(window, "matchMedia", {
      writable: true,
      configurable: true,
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
    await i18n.changeLanguage("en-US");
  });

  beforeEach(() => {
    listLoginLogs.mockClear();
  });

  it("uses the shared page cache when the page remounts", async () => {
    const queryClient = new QueryClient();
    const first = render(pageTree(queryClient));
    await screen.findAllByText("admin");
    expect(listLoginLogs).toHaveBeenCalledTimes(1);
    first.unmount();

    render(pageTree(queryClient));
    await screen.findAllByText("admin");
    expect(listLoginLogs).toHaveBeenCalledTimes(1);
  });

  it("requests the next page when pagination changes", async () => {
    render(pageTree(new QueryClient()));
    await screen.findAllByText("admin");

    const next = document.querySelector(".ant-pagination-next button") as HTMLButtonElement | null;
    expect(next).toBeTruthy();
    fireEvent.click(next!);

    await waitFor(() =>
      expect(listLoginLogs).toHaveBeenLastCalledWith(
        expect.objectContaining({ page: 2, pageSize: 20 }),
      ),
    );
  });

});
