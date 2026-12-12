import { cleanup, render, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { toNavTree } from "@/core/menu/runtime";
import { menuDefaults } from "@/core/menu/model";
import { useDocumentTitle } from "@/app/document-title";
import { MenuProvider, useMenus } from "@/runtime/menu-context";
import { MemoryRouter } from "react-router";
import { I18nextProvider } from "react-i18next";
import i18n from "@/core/i18n";

const inbox = vi.fn();

const inboxTree = [
  menuDefaults({
    id: "ops.messaging.inbox",
    title: "Inbox",
    title_i18n: { "en-US": "Inbox", "zh-CN": "收件箱" },
    menu_type: "menu",
    path: "/ops/messaging/inbox",
    component_key: "ops.messaging.inbox",
    sort: 1,
  }),
];

vi.mock("@/runtime/forge-client", () => ({
  adminApi: {
    messagingInbox: () => inbox(),
  },
  client: {
    get: async () => ({ data: inboxTree }),
  },
}));

vi.mock("@/core/auth/identity", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/core/auth/identity")>()),
  useIdentity: () => ({ data: { id: "u1" }, isLoading: false }),
}));

vi.mock("@/runtime/registry-handle", () => ({
  hasComponent: () => true,
}));

vi.mock("@/runtime/menu-cache", () => ({
  browserMenuStorage: () => ({ getItem: () => null, setItem: () => undefined }),
  readCachedMenuTree: () => inboxTree,
  writeCachedMenuTree: () => undefined,
}));

function TitleProbe() {
  useDocumentTitle();
  return null;
}

function NavProbe({ onNav }: { onNav: (badge?: string | null) => void }) {
  const { nav, unreadCount } = useMenus();
  onNav(nav[0]?.badgeText ?? null);
  return <span data-unread={unreadCount} />;
}

describe("messaging unread badge", () => {
  beforeEach(() => {
    inbox.mockReset().mockResolvedValue({ data: [], total: 0, unread: 3 });
    document.title = "Forge Admin";
  });

  afterEach(() => {
    cleanup();
  });

  it("applies badgeOf overlay for inbox unread", () => {
    const tree = [
      menuDefaults({
        id: "ops.messaging.inbox",
        title: "Inbox",
        menu_type: "menu",
        path: "/ops/messaging/inbox",
        component_key: "ops.messaging.inbox",
        sort: 1,
      }),
    ];
    const nav = toNavTree(tree, "en-US", {
      badgeOf: (node) =>
        node.component_key === "ops.messaging.inbox"
          ? { badgeText: "3", badgeDot: true }
          : null,
    });
    expect(nav[0]).toMatchObject({ badgeText: "3", badgeDot: true });
  });

  it("renders unread count in the menu badge and document title", async () => {
    let badge: string | null | undefined;
    render(
      <MemoryRouter initialEntries={["/ops/messaging/inbox"]}>
        <QueryClientProvider client={new QueryClient()}>
          <I18nextProvider i18n={i18n}>
            <MenuProvider>
              <TitleProbe />
              <NavProbe onNav={(value) => {
                badge = value;
              }} />
            </MenuProvider>
          </I18nextProvider>
        </QueryClientProvider>
      </MemoryRouter>,
    );

    await waitFor(() => expect(inbox).toHaveBeenCalled());
    await waitFor(() => expect(badge).toBe("3"));
    await waitFor(() => expect(document.title.startsWith("(3) ")).toBe(true));
  });
});
