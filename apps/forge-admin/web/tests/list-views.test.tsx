import { act, render, screen, waitFor } from "@testing-library/react";
import {
  QueryClient,
  QueryClientProvider,
} from "@tanstack/react-query";
import { App as AntdApp } from "antd";
import { Activity } from "react";
import { I18nextProvider } from "react-i18next";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import { ADMIN_QUERY_CLIENT_CONFIG } from "@/runtime/query-client";
import { useListViews } from "@/runtime/list-views";

const savedViewMocks = vi.hoisted(() => ({
  list: vi.fn(async () => []),
}));

vi.mock("@/core/resources/saved-views", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/core/resources/saved-views")>();
  return {
    ...actual,
    createSavedViewProvider: () => ({
      list: savedViewMocks.list,
      create: vi.fn(),
      patch: vi.fn(),
      remove: vi.fn(),
    }),
  };
});

vi.mock("@/runtime/forge-client", () => ({
  client: {},
}));

const VIEW_COLUMNS = [{ key: "name", label: "Name" }];

function ViewsProbe() {
  useListViews("customers", VIEW_COLUMNS);
  return <span>views-ready</span>;
}

describe("useListViews", () => {
  beforeEach(() => {
    savedViewMocks.list.mockClear();
  });

  it("does not reload saved views when a hidden Activity becomes visible", async () => {
    const queryClient = new QueryClient({
      defaultOptions: {
        ...ADMIN_QUERY_CLIENT_CONFIG.defaultOptions,
        queries: {
          ...ADMIN_QUERY_CLIENT_CONFIG.defaultOptions?.queries,
          retry: false,
        },
      },
    });
    const tree = (mode: "visible" | "hidden") => (
      <QueryClientProvider client={queryClient}>
        <I18nextProvider i18n={i18n}>
          <AntdApp>
            <Activity mode={mode}>
              <ViewsProbe />
            </Activity>
          </AntdApp>
        </I18nextProvider>
      </QueryClientProvider>
    );

    const view = render(tree("visible"));
    await waitFor(() => expect(savedViewMocks.list).toHaveBeenCalledTimes(1));
    expect(screen.getByText("views-ready")).toBeTruthy();

    await act(async () => {
      view.rerender(tree("hidden"));
    });
    await act(async () => {
      view.rerender(tree("visible"));
      await new Promise((resolve) => setTimeout(resolve, 25));
    });

    expect(savedViewMocks.list).toHaveBeenCalledTimes(1);
  });
});
