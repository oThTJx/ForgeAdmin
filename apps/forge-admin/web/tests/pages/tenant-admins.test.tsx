import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import TenantsPage from "../../src/modules/console/tenants/page";
import { buildTenantPayload } from "../../src/modules/console/tenants/payload";

const writes = vi.hoisted(() => ({
  post: [] as { path: string; body: Record<string, unknown> }[],
  put: [] as { path: string; body: Record<string, unknown> }[],
}));

const directory = vi.hoisted(() => ({
  rows: [
    { id: "a", username: "alice", is_super_admin: false },
    { id: "b", username: "bob", is_super_admin: false },
    { id: "c", username: "carol", is_super_admin: false },
    { id: "root", username: "root", is_super_admin: true },
  ],
  calls: [] as string[],
  fail: false,
}));

const identity = vi.hoisted(() => ({ mode: "multi" as "single" | "multi" }));

vi.mock("@/runtime/forge-client", () => {
  const tenants = [
    {
      id: "t1",
      name: "Alpha",
      status: "active",
      description: null,
      product_ids: ["commerce.suite"],
      admin_user_ids: ["z1", "z2"],
      admin_usernames: ["zoe", "yuri"],
      created_at: 0,
      updated_at: 0,
      user_count: 2,
      dept_count: 0,
    },
  ];
  return {
    client: {
      get: async (path: string) => {
        if (path === "/admin/product-catalog") {
          return {
            data: [{ id: "commerce.suite", title: "Commerce", apps: ["forge.app.mall"] }],
          };
        }
        if (path.startsWith("/admin/tenants")) {
          return { data: tenants, total: tenants.length };
        }
        return { data: [] };
      },
      post: async (path: string, body: Record<string, unknown>) => {
        writes.post.push({ path, body });
        return { data: { id: "t4" } };
      },
      put: async (path: string, body: Record<string, unknown>) => {
        writes.put.push({ path, body });
        return { data: { id: "t1" } };
      },
      del: async () => ({ ok: true }),
    },
    adminApi: {
      systemUsers: async (q?: string) => {
        directory.calls.push(q ?? "");
        if (directory.fail) throw new Error("directory unavailable");
        const needle = (q ?? "").trim().toLowerCase();
        return {
          data: directory.rows.filter(
            (user) => !needle || user.username.toLowerCase().includes(needle),
          ),
          total: directory.rows.length,
        };
      },
    },
  };
});

vi.mock("@/core/auth/identity", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/core/auth/identity")>()),
  useIdentity: () => ({
    data: {
      tenant_mode: identity.mode,
      is_super_admin: true,
      permissions: ["*"],
    },
  }),
}));

describe("tenant payload", () => {
  it("creates a tenant with a normalized owner email and no admin list", () => {
    const payload = buildTenantPayload(
      {
        name: " T ",
        status: "active",
        product_ids: [" commerce.suite ", "commerce.suite", "content.suite", " "],
        owner_email: " Owner@Example.com ",
        admin_user_ids: ["a"],
      },
      "multi",
    );
    expect(payload).toMatchObject({
      name: "T",
      product_ids: ["commerce.suite", "content.suite"],
      owner_email: "owner@example.com",
    });
    expect(payload).not.toHaveProperty("admin_user_ids");
  });

  it("includes optional owner fields and attachments only when set", () => {
    const payload = buildTenantPayload(
      {
        name: "T",
        status: "active",
        owner_email: "a@example.com",
        owner_name: " Alice ",
        initial_password: "secret123",
        attachment_file_ids: ["f1", "f1", " "],
      },
      "single",
    );
    expect(payload.product_ids).toEqual([]);
    expect(payload).toMatchObject({
      owner_email: "a@example.com",
      owner_name: "Alice",
      initial_password: "secret123",
      attachment_file_ids: ["f1"],
    });
  });

  it("updates administrators on edit with normalized unique ids", () => {
    const payload = buildTenantPayload(
      { name: "T", status: "active", admin_user_ids: [" b ", "a", "b", ""] },
      "multi",
      { kind: "edit", currentAdminIds: ["a", "b"] },
    );
    expect(payload.admin_user_ids).toEqual(["b", "a"]);
    expect(payload).not.toHaveProperty("owner_email");
  });

  it("omits an untouched empty admin set on edit", () => {
    const payload = buildTenantPayload(
      { name: "T", status: "active", admin_user_ids: [] },
      "multi",
      { kind: "edit", currentAdminIds: [] },
    );
    expect(JSON.parse(JSON.stringify(payload))).not.toHaveProperty(
      "admin_user_ids",
    );
  });
});

describe("TenantsPage", () => {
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
    writes.post.length = 0;
    writes.put.length = 0;
    directory.calls.length = 0;
    directory.fail = false;
    identity.mode = "multi";
  });

  afterEach(cleanup);

  function renderPage() {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    return render(
      <QueryClientProvider client={queryClient}>
        <I18nextProvider i18n={i18n}>
          <ConfigProvider>
            <App>
              <TenantsPage />
            </App>
          </ConfigProvider>
        </I18nextProvider>
      </QueryClientProvider>,
    );
  }

  function row(name: string): HTMLElement {
    return screen.getByText(name).closest("tr") as HTMLElement;
  }

  it("creates a tenant with the owner email and selected products", async () => {
    renderPage();
    await screen.findByText("Alpha");

    fireEvent.click(screen.getByRole("button", { name: /Add tenant/i }));
    const dialog = await screen.findByRole("dialog");
    fireEvent.change(within(dialog).getByTestId("tenant-name"), {
      target: { value: "Delta" },
    });
    fireEvent.change(within(dialog).getByTestId("tenant-owner-email"), {
      target: { value: "Owner@Example.com" },
    });

    // Multi mode requires at least one product; the owner email is the identity
    // that receives the Owner role and activation ticket.
    const productSelect = within(dialog)
      .getByTestId("tenant-products")
      .closest(".ant-select") as HTMLElement;
    fireEvent.mouseDown(productSelect.querySelector("input") ?? productSelect);
    const dropdown = await waitFor(() => {
      const pod = document.querySelector<HTMLElement>(".ant-select-dropdown:not(.ant-select-dropdown-hidden)");
      if (!pod) throw new Error("product dropdown not open");
      return pod;
    });
    fireEvent.click(await within(dropdown).findByText("Commerce"));

    fireEvent.click(within(dialog).getByRole("button", { name: /^Save$/ }));

    await waitFor(() => expect(writes.post).toHaveLength(1));
    expect(writes.post[0].path).toBe("/admin/tenants");
    expect(writes.post[0].body).toMatchObject({
      name: "Delta",
      product_ids: ["commerce.suite"],
      owner_email: "owner@example.com",
    });
    expect(writes.post[0].body).not.toHaveProperty("admin_user_ids");
  }, 60_000);

  it("shows the owner picker only when editing an existing tenant", async () => {
    renderPage();
    await screen.findByText("Alpha");

    fireEvent.click(screen.getByRole("button", { name: /Add tenant/i }));
    const createDialog = await screen.findByRole("dialog");
    expect(within(createDialog).queryByTestId("tenant-admins")).toBeNull();
    fireEvent.click(within(createDialog).getByRole("button", { name: /Close/i }));
    await waitFor(() =>
      expect(screen.queryByRole("dialog")).toBeNull(),
    );

    fireEvent.click(within(row("Alpha")).getByRole("button", { name: /^Edit$/ }));
    const editDialog = await screen.findByRole("dialog");
    expect(within(editDialog).getByTestId("tenant-admins")).toBeTruthy();
  }, 60_000);

  it("suspends and exports through the lifecycle actions", async () => {
    renderPage();
    await screen.findByText("Alpha");

    fireEvent.click(within(row("Alpha")).getByRole("button", { name: /^Suspend$/ }));
    await waitFor(() =>
      expect(writes.post.some((write) => write.path === "/admin/tenants/t1/suspend")).toBe(true),
    );

    fireEvent.click(within(row("Alpha")).getByRole("button", { name: /^Export$/ }));
    await waitFor(() =>
      expect(writes.post.some((write) => write.path === "/admin/tenants/t1/export")).toBe(true),
    );
  }, 60_000);
});
