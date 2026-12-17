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

/** Users directory the remote search reads; only page one lives here. */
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

/** Tenant scope the identity mock reports; tests switch it to `single`. */
const identity = vi.hoisted(() => ({ mode: "multi" as "single" | "multi" }));

vi.mock("@/runtime/forge-client", () => {
  const tenants = [
    {
      id: "t1",
      name: "Alpha",
      status: "active",
      description: null,
      product_ids: ["commerce.suite"],
      // These two lie outside the directory page: the prefill must not depend
      // on the fetched page to render their names.
      admin_user_ids: ["z1", "z2"],
      admin_usernames: ["zoe", "yuri"],
      created_at: 0,
      updated_at: 0,
      user_count: 2,
      dept_count: 0,
    },
    {
      id: "t2",
      name: "Beta",
      status: "active",
      description: null,
      product_ids: ["commerce.suite"],
      admin_user_ids: ["s1", "s2", "s3", "s4", "s5"],
      admin_usernames: ["anna", "ben", "cara", "dana", "evan"],
      created_at: 0,
      updated_at: 0,
      user_count: 5,
      dept_count: 0,
    },
    {
      id: "t3",
      name: "Gamma",
      status: "active",
      description: null,
      product_ids: ["commerce.suite"],
      // A legacy tenant created before administrators were named.
      admin_user_ids: [],
      admin_usernames: [],
      created_at: 0,
      updated_at: 0,
      user_count: 0,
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

  it("normalizes both id lists the same way: trim blanks, first occurrence wins", () => {
    const payload = buildTenantPayload(
      {
        name: "T",
        status: "active",
        product_ids: [" commerce.suite ", "commerce.suite", "content.suite", " "],
        admin_user_ids: [" b ", "a", "   ", "b", "", "a "],
      },
      "multi",
    );
    expect(payload.product_ids).toEqual(["commerce.suite", "content.suite"]);
    expect(payload.admin_user_ids).toEqual(["b", "a"]);
  });

  it("sends the administrator list in single mode too", () => {
    const payload = buildTenantPayload(
      { name: "T", status: "active", admin_user_ids: ["a"] },
      "single",
    );
    // A tenant is created with an administrator in both scope modes, so the key
    // travels even though a single-deployment tenant owns no product.
    expect(payload.admin_user_ids).toEqual(["a"]);
    expect(JSON.parse(JSON.stringify(payload))).toHaveProperty(
      "admin_user_ids",
      ["a"],
    );
  });

  it("always sends the administrator key on create, even when empty", () => {
    for (const mode of ["multi", "single"] as const) {
      const payload = buildTenantPayload({ name: "T", status: "active" }, mode);
      // The key is always present so the server's `tenant_admin_required`
      // answers instead of the field silently never arriving.
      expect(payload.admin_user_ids).toEqual([]);
      expect(JSON.parse(JSON.stringify(payload))).toHaveProperty(
        "admin_user_ids",
        [],
      );
    }
  });

  it("always sends the full set for an edited tenant that has administrators", () => {
    const payload = buildTenantPayload(
      { name: "T", status: "active", admin_user_ids: ["b", "a"] },
      "multi",
      { kind: "edit", currentAdminIds: ["a", "b"] },
    );
    expect(payload.admin_user_ids).toEqual(["b", "a"]);
    // Even an explicit removal travels: the server refuses to strip the last one.
    const emptied = buildTenantPayload(
      { name: "T", status: "active", admin_user_ids: [] },
      "multi",
      { kind: "edit", currentAdminIds: ["a"] },
    );
    expect(emptied.admin_user_ids).toEqual([]);
  });

  it("omits an untouched empty set, so a legacy tenant stays renamable", () => {
    const payload = buildTenantPayload(
      { name: "T", status: "active", admin_user_ids: [] },
      "multi",
      { kind: "edit", currentAdminIds: [] },
    );
    expect(JSON.parse(JSON.stringify(payload))).not.toHaveProperty(
      "admin_user_ids",
    );
  });

  it("sends a freshly picked set for a legacy tenant that had none", () => {
    const payload = buildTenantPayload(
      { name: "T", status: "active", admin_user_ids: [" a "] },
      "multi",
      { kind: "edit", currentAdminIds: [] },
    );
    expect(payload.admin_user_ids).toEqual(["a"]);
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

  /** Open the dropdown of one select (test ids sit on the inner input). */
  function openSelect(control: HTMLElement) {
    const selector = control.closest(".ant-select") ?? control;
    fireEvent.mouseDown(selector.querySelector("input") ?? selector);
  }

  /** The dropdown opened last. */
  async function lastDropdown() {
    return waitFor(() => {
      const pods = Array.from(
        document.querySelectorAll<HTMLElement>(".ant-select-dropdown"),
      ).filter((pod) => !pod.className.includes("hidden"));
      const pod = pods[pods.length - 1];
      if (!pod) throw new Error("select dropdown not open");
      return pod;
    });
  }

  /** Click the option labelled `label` in the dropdown opened last. */
  async function pickOption(label: string) {
    const dropdown = await lastDropdown();
    fireEvent.click(await within(dropdown).findByText(label));
  }

  /** The table row that renders `name`. */
  function row(name: string): HTMLElement {
    return screen.getByText(name).closest("tr") as HTMLElement;
  }

  it("submits both selected administrators when creating a tenant", async () => {
    renderPage();
    await screen.findByText("Alpha");

    fireEvent.click(screen.getByRole("button", { name: /Add tenant/i }));
    const dialog = await screen.findByRole("dialog");
    fireEvent.change(within(dialog).getByTestId("tenant-name"), {
      target: { value: "Delta" },
    });

    // The product assignment is required in multi mode and decides the system
    // role the administrators receive.
    openSelect(within(dialog).getByTestId("tenant-products"));
    await pickOption("Commerce");

    openSelect(within(dialog).getByTestId("tenant-admins"));
    const dropdown = await lastDropdown();
    await within(dropdown).findByText("alice");
    // The server refuses a platform operator, so the picker never offers one.
    expect(within(dropdown).queryByText("root")).toBeNull();
    await pickOption("alice");
    await pickOption("bob");

    fireEvent.click(within(dialog).getByRole("button", { name: /^Save$/ }));

    await waitFor(() => expect(writes.post).toHaveLength(1));
    expect(writes.post[0].path).toBe("/admin/tenants");
    expect(writes.post[0].body).toMatchObject({
      name: "Delta",
      product_ids: ["commerce.suite"],
      admin_user_ids: ["a", "b"],
    });
  }, 60_000);

  it("offers and submits administrators in single mode too", async () => {
    identity.mode = "single";
    renderPage();
    await screen.findByText("Alpha");

    fireEvent.click(screen.getByRole("button", { name: /Add tenant/i }));
    const dialog = await screen.findByRole("dialog");
    fireEvent.change(within(dialog).getByTestId("tenant-name"), {
      target: { value: "Solo" },
    });

    // The product assignment is multi-only; the administrator picker is not.
    expect(within(dialog).queryByTestId("tenant-products")).toBeNull();
    openSelect(within(dialog).getByTestId("tenant-admins"));
    await pickOption("alice");

    fireEvent.click(within(dialog).getByRole("button", { name: /^Save$/ }));

    await waitFor(() => expect(writes.post).toHaveLength(1));
    expect(writes.post[0].body).toMatchObject({
      name: "Solo",
      admin_user_ids: ["a"],
    });
    expect(writes.post[0].body.product_ids).toEqual([]);
  }, 60_000);

  it("refuses to create a tenant without an administrator", async () => {
    identity.mode = "single";
    renderPage();
    await screen.findByText("Alpha");

    fireEvent.click(screen.getByRole("button", { name: /Add tenant/i }));
    const dialog = await screen.findByRole("dialog");
    fireEvent.change(within(dialog).getByTestId("tenant-name"), {
      target: { value: "Nobody" },
    });

    fireEvent.click(within(dialog).getByRole("button", { name: /^Save$/ }));

    await waitFor(() =>
      expect(
        within(dialog).getByText("Select at least one administrator"),
      ).toBeTruthy(),
    );
    expect(writes.post).toHaveLength(0);
  }, 60_000);

  it("searches the directory remotely instead of paging it", async () => {
    renderPage();
    await screen.findByText("Alpha");

    fireEvent.click(screen.getByRole("button", { name: /Add tenant/i }));
    const dialog = await screen.findByRole("dialog");
    const select = within(dialog)
      .getByTestId("tenant-admins")
      .closest(".ant-select") as HTMLElement;
    openSelect(within(dialog).getByTestId("tenant-admins"));
    await waitFor(() => expect(directory.calls).toContain(""));

    // Typing reaches the remote search (debounced), so an administrator beyond
    // the first page is still pickable.
    fireEvent.change(select.querySelector("input") as HTMLElement, {
      target: { value: "car" },
    });
    await waitFor(() => expect(directory.calls).toContain("car"), {
      timeout: 2000,
    });
    const dropdown = await lastDropdown();
    await within(dropdown).findByText("carol");
    await pickOption("carol");
    // Selecting clears the search box, so the picker is not left stuck on one
    // remote result.
    await waitFor(() =>
      expect((select.querySelector("input") as HTMLInputElement).value).toBe(""),
    );
  }, 60_000);

  it("prefills a tenant's administrators with their names and submits the full set", async () => {
    renderPage();
    await screen.findByText("Alpha");

    fireEvent.click(within(row("Alpha")).getByRole("button", { name: /^Edit$/ }));
    const dialog = await screen.findByRole("dialog");

    const adminSelect = within(dialog)
      .getByTestId("tenant-admins")
      .closest(".ant-select") as HTMLElement;
    await waitFor(() => {
      const selected = Array.from(
        adminSelect.querySelectorAll(".ant-select-selection-item"),
      ).map((item) => item.textContent?.trim());
      // z1/z2 are absent from the directory page: the row's own names seed it.
      expect(selected).toEqual(["zoe", "yuri"]);
    });

    fireEvent.click(within(dialog).getByRole("button", { name: /^Save$/ }));

    await waitFor(() => expect(writes.put).toHaveLength(1));
    expect(writes.put[0].path).toBe("/admin/tenants/t1");
    // The edit sends the full set: the server reconciles removals from it.
    expect(writes.put[0].body).toMatchObject({
      product_ids: ["commerce.suite"],
      admin_user_ids: ["z1", "z2"],
    });
  }, 60_000);

  it("renames a legacy tenant without administrators", async () => {
    renderPage();
    await screen.findByText("Gamma");

    fireEvent.click(within(row("Gamma")).getByRole("button", { name: /^Edit$/ }));
    const dialog = await screen.findByRole("dialog");

    fireEvent.click(within(dialog).getByRole("button", { name: /^Save$/ }));

    await waitFor(() => expect(writes.put).toHaveLength(1));
    expect(writes.put[0].path).toBe("/admin/tenants/t3");
    // Omitted, not `[]`: the server refuses an explicit empty set, and omitting
    // it leaves the (empty) administrator side untouched.
    expect(
      JSON.parse(JSON.stringify(writes.put[0].body)),
    ).not.toHaveProperty("admin_user_ids");
  }, 60_000);

  it("collapses administrator tags beyond the first three", async () => {
    renderPage();
    await screen.findByText("Beta");

    const beta = row("Beta");
    expect(within(beta).getByText("anna")).toBeTruthy();
    expect(within(beta).getByText("ben")).toBeTruthy();
    expect(within(beta).getByText("cara")).toBeTruthy();
    expect(within(beta).queryByText("dana")).toBeNull();
    expect(within(beta).queryByText("evan")).toBeNull();
    expect(within(beta).getByText("+2")).toBeTruthy();
  }, 60_000);

  it("surfaces a failing directory instead of an empty select", async () => {
    directory.fail = true;
    renderPage();
    await screen.findByText("Alpha");

    fireEvent.click(screen.getByRole("button", { name: /Add tenant/i }));
    const dialog = await screen.findByRole("dialog");
    openSelect(within(dialog).getByTestId("tenant-admins"));

    await waitFor(() =>
      expect(within(dialog).getAllByText("directory unavailable").length).toBeGreaterThan(0),
    );
  }, 60_000);
});
