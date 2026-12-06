import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { beforeAll, describe, expect, it, vi } from "vitest";
import i18n from "../../src/i18n";
import { MembersPage } from "../../src/pages/members";

const listMembers = vi.fn(async ({ start = 0, limit = 50 }) => ({
  data: Array.from({ length: Math.min(limit, 60 - start) }, (_, index) => ({
    id: `member-${start + index + 1}`,
    mobile: `1380000${String(start + index + 1).padStart(4, "0")}`,
    nickname: `Member ${start + index + 1}`,
    status: "active",
  })),
  total: 60,
}));

vi.mock("@/forge-client", () => ({
  adminApi: {
    members: {
      list: (query: { start?: number; limit?: number }) => listMembers(query),
    },
  },
}));

describe("MembersPage", () => {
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
    const getComputedStyle = window.getComputedStyle.bind(window);
    vi.spyOn(window, "getComputedStyle").mockImplementation((element) =>
      getComputedStyle(element),
    );
    await i18n.changeLanguage("en-US");
  });

  it("loads the requested server page instead of paginating only the first 50 rows", async () => {
    render(
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>
            <MembersPage />
          </App>
        </ConfigProvider>
      </I18nextProvider>,
    );

    await screen.findByText("Member 1");
    expect(listMembers).toHaveBeenLastCalledWith({ start: 0, limit: 50 });

    fireEvent.click(screen.getByTitle("Next Page"));

    await waitFor(() =>
      expect(listMembers).toHaveBeenLastCalledWith({ start: 50, limit: 50 }),
    );
    expect(await screen.findByText("Member 51")).toBeTruthy();
  });
});
