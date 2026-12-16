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
import TenantsPage from "../../src/modules/system/tenants/page";
import { buildTenantPayload } from "../../src/modules/system/tenants/payload";

const writes = vi.hoisted(() => ({
  post: [] as { path: string; body: Record<string, unknown> }[],
  put: [] as { path: string; body: Record<string, unknown> }[],
}));

vi.mock("@/runtime/forge-client", () => {
  const tenants = [
    {
      id: "t1",
      name: "Alpha",
      status: "active",
      description: null,
      product_ids: ["commerce.suite"],
      admin_user_ids: ["a", "b"],
      admin_usernames: ["alice", "bob"],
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
        if (path.startsWith("/admin/users?")) {
          return {
            data: [
              { id: "a", username: "alice" },
              { id: "b", username: "bob" },
              { id: "c", username: "carol" },
            ],
          };
        }
        if (path.startsWith("/admin/tenants")) {
          return { data: tenants, total: tenants.length };
        }
        return { data: [] };
      },
      post: async (path: string, body: Record<string, unknown>) => {
        writes.post.push({ path, body });
        return { data: { id: "t2" } };
      },
      put: async (path: string, body: Record<string, unknown>) => {
        writes.put.push({ path, body });
        return { data: { id: "t1" } };
      },
      del: async () => ({ ok: true }),
    },
  };
});

vi.mock("@/core/auth/identity", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/core/auth/identity")>()),
  useIdentity: () => ({
    data: { tenant_mode: "multi", is_super_admin: true, permissions: ["*"] },
  }),
}));

describe("tenant administrator payload", () => {
  it("sends every administrator picked for a new tenant", () => {
    expect(
      buildTenantPayload(
        {
          name: " T ",
          status: "active",
          product_ids: ["commerce.suite"],
          admin_user_ids: ["a", "b"],
        },
        "multi",
      ),
    ).toMatchObject({
      name: "T",
      product_ids: ["commerce.suite"],
      admin_user_ids: ["a", "b"],
    });
  });

  it("trims blanks and collapses duplicates, keeping the first occurrence", () => {
    const payload = buildTenantPayload(
      {
        name: "T",
        status: "active",
        admin_user_ids: [" b ", "a", "   ", "b", "", "a "],
      },
      "multi",
    );
    expect(payload.admin_user_ids).toEqual(["b", "a"]);
  });

  it("omits the administrator list in single mode", () => {
    const payload = buildTenantPayload(
      { name: "T", status: "active", admin_user_ids: ["a"] },
      "single",
    );
    // The server refuses an explicit empty administrator set; a single-mode
    // tenant owns no product, so the key never travels.
    expect(payload.admin_user_ids).toBeUndefined();
    expect(JSON.parse(JSON.stringify(payload))).not.toHaveProperty(
      "admin_user_ids",
    );
  });
});

describe("TenantsPage administrators", () => {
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

  /** Open the dropdown of one select (test ids sit on the inner input). */
  function openSelect(control: HTMLElement) {
    const selector = control.closest(".ant-select") ?? control;
    fireEvent.mouseDown(selector.querySelector("input") ?? selector);
  }

  /** Click the option labelled `label` in the dropdown opened last. */
  async function pickOption(label: string) {
    const dropdown = await waitFor(() => {
      const pods = Array.from(
        document.querySelectorAll<HTMLElement>(".ant-select-dropdown"),
      ).filter((pod) => !pod.className.includes("hidden"));
      const pod = pods[pods.length - 1];
      if (!pod) throw new Error("select dropdown not open");
      return pod;
    });
    fireEvent.click(await within(dropdown).findByText(label));
  }

  it("submits both selected administrators when creating a tenant", async () => {
    renderPage();
    await screen.findByText("Alpha");

    fireEvent.click(screen.getByRole("button", { name: /Add tenant/i }));
    const dialog = await screen.findByRole("dialog");
    fireEvent.change(within(dialog).getByTestId("tenant-name"), {
      target: { value: "Beta" },
    });

    // The product assignment is required in multi mode and decides the system
    // role the administrators receive.
    openSelect(within(dialog).getByTestId("tenant-products"));
    await pickOption("Commerce");

    openSelect(within(dialog).getByTestId("tenant-admins"));
    await pickOption("alice");
    await pickOption("bob");

    fireEvent.click(within(dialog).getByRole("button", { name: /^Save$/ }));

    await waitFor(() => expect(writes.post).toHaveLength(1));
    expect(writes.post[0].path).toBe("/admin/tenants");
    expect(writes.post[0].body).toMatchObject({
      name: "Beta",
      product_ids: ["commerce.suite"],
      admin_user_ids: ["a", "b"],
    });
  }, 60_000);

  it("prefills the edited tenant's administrators and submits the full set", async () => {
    renderPage();
    await screen.findByText("Alpha");

    fireEvent.click(screen.getByRole("button", { name: /^Edit$/ }));
    const dialog = await screen.findByRole("dialog");

    const adminSelect = within(dialog)
      .getByTestId("tenant-admins")
      .closest(".ant-select") as HTMLElement;
    await waitFor(() => {
      const selected = Array.from(
        adminSelect.querySelectorAll(".ant-select-selection-item"),
      ).map((item) => item.textContent?.trim());
      expect(selected).toEqual(["alice", "bob"]);
    });

    fireEvent.click(within(dialog).getByRole("button", { name: /^Save$/ }));

    await waitFor(() => expect(writes.put).toHaveLength(1));
    expect(writes.put[0].path).toBe("/admin/tenants/t1");
    // The edit sends the full set: the server reconciles removals from it.
    expect(writes.put[0].body).toMatchObject({
      product_ids: ["commerce.suite"],
      admin_user_ids: ["a", "b"],
    });
  }, 60_000);
});
