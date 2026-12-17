import { cleanup, render, screen } from "@testing-library/react";
import { Profiler, type ProfilerOnRenderCallback } from "react";
import { MemoryRouter } from "react-router";
import { afterEach, describe, expect, it, vi } from "vitest";
import { TabProvider, useTabActivePath, useTabs } from "@/runtime/tab-context";

vi.mock("@/runtime/menu-context", () => ({
  useMenus: () => ({
    tree: [],
    flat: [
      {
        path: "/dashboard",
        title: "Dashboard",
        titleI18n: { "zh-CN": "工作台", "en-US": "Dashboard" },
        componentKey: "dashboard",
        visible: true,
      },
      {
        path: "/system/users",
        title: "Users",
        titleI18n: { "zh-CN": "用户", "en-US": "Users" },
        componentKey: "system.users",
        visible: true,
      },
    ],
    error: null,
    loading: false,
    reload: vi.fn(),
    nav: [],
  }),
}));

vi.mock("@/runtime/prefetch", () => ({
  prefetchComponent: vi.fn(),
}));

// The tab store scopes its keys by session identity; this layout probe needs
// no live query client, so the identity hook is stubbed with a tenant session.
vi.mock("@/core/auth/identity", () => ({
  useIdentity: () => ({
    data: {
      id: "u1",
      tenant_binding: { kind: "tenant", tenant_id: "t1" },
      domain: "tenant",
      product_id: "commerce.suite",
      permissions: [],
    },
  }),
}));

function ShellProbe({ onRender }: { onRender: ProfilerOnRenderCallback }) {
  const tabs = useTabs();
  return (
    <Profiler id="shell" onRender={onRender}>
      <div data-testid="shell-keys">{Object.keys(tabs).sort().join(",")}</div>
    </Profiler>
  );
}

function ActiveProbe() {
  return <div data-testid="active">{useTabActivePath()}</div>;
}

describe("tab active-path isolation", () => {
  afterEach(() => {
    cleanup();
  });

  it("keeps active path off the tabs context object", () => {
    let renders = 0;
    render(
      <MemoryRouter initialEntries={["/dashboard"]}>
        <TabProvider>
          <ShellProbe onRender={() => {
            renders += 1;
          }}
          />
          <ActiveProbe />
        </TabProvider>
      </MemoryRouter>,
    );

    expect(screen.getByTestId("active").textContent).toBe("/dashboard");
    expect(screen.getByTestId("shell-keys").textContent).not.toContain("active");
    expect(screen.getByTestId("shell-keys").textContent).toContain("tabs");
    expect(renders).toBeGreaterThan(0);
  });
});
