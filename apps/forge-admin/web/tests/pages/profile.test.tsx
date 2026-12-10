import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { App, ConfigProvider } from "antd";
import { Activity } from "react";
import { I18nextProvider } from "react-i18next";
import {
  afterEach,
  beforeAll,
  beforeEach,
  describe,
  expect,
  it,
  vi,
} from "vitest";
import i18n from "@/core/i18n";
import ProfilePage from "../../src/modules/profile/page";

const mocks = vi.hoisted(() => ({
  me: vi.fn(),
  depts: vi.fn(),
  roles: vi.fn(),
  security: vi.fn(),
  mfaStatus: vi.fn(),
  listApiKeys: vi.fn(),
}));

vi.mock("@/runtime/auth/auth-provider", () => ({
  useAuth: () => ({
    logout: vi.fn(),
    login: vi.fn(),
    identity: null,
    isLoading: false,
    isAuthenticated: true,
    refetch: vi.fn(),
  }),
}));

vi.mock("@/runtime/forge-client", () => ({
  authApi: {
    me: mocks.me,
    mfaStatus: mocks.mfaStatus,
    listApiKeys: mocks.listApiKeys,
    changePassword: vi.fn(),
    totpEnroll: vi.fn(),
    totpConfirm: vi.fn(),
    totpDisable: vi.fn(),
    issueApiKey: vi.fn(),
    revokeApiKey: vi.fn(),
    webauthnRegisterSoft: vi.fn(),
    webauthnRevoke: vi.fn(),
  },
  client: {
    get: (url: string) => {
      if (url.startsWith("/admin/depts")) return mocks.depts();
      if (url.startsWith("/admin/roles")) return mocks.roles();
      if (url === "/admin/security/status") return mocks.security();
      throw new Error(`unexpected URL: ${url}`);
    },
  },
}));

const identity = {
  id: "u1",
  username: "admin",
  status: "active",
  dept_id: "d1",
  role_ids: ["r1"],
  locale: "zh-CN",
  permissions: [],
};

function pageTree(
  queryClient = new QueryClient(),
  mode: "visible" | "hidden" = "visible",
) {
  return (
    <QueryClientProvider client={queryClient}>
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>
            <Activity mode={mode}>
              <ProfilePage />
            </Activity>
          </App>
        </ConfigProvider>
      </I18nextProvider>
    </QueryClientProvider>
  );
}

describe("ProfilePage", () => {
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
    mocks.me.mockReset().mockResolvedValue(identity);
    mocks.depts.mockReset().mockResolvedValue({
      data: [{ id: "d1", name: "Platform" }],
    });
    mocks.roles.mockReset().mockResolvedValue({
      data: [{ id: "r1", name: "Administrator" }],
    });
    mocks.security.mockReset().mockResolvedValue({
      data: {
        totp_mfa: { admin_ux: "wired" },
        api_keys: { admin_ux: "partial" },
      },
    });
    mocks.mfaStatus.mockReset().mockResolvedValue({
      totp: false,
      webauthn: [],
    });
    mocks.listApiKeys.mockReset().mockResolvedValue({ data: [] });
  });

  afterEach(cleanup);

  it("keeps identity and security visible when department lookup fails", async () => {
    mocks.depts.mockRejectedValue(new Error("depts unavailable"));
    render(pageTree());

    expect((await screen.findAllByText("admin")).length).toBeGreaterThan(0);
    expect(await screen.findByText(i18n.t("profile.totp"))).toBeTruthy();
    expect((await screen.findAllByText("d1")).length).toBeGreaterThan(0);
  });

  it("does not load optional security data before its surface is wired", async () => {
    render(pageTree());

    await waitFor(() => expect(mocks.me).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(mocks.mfaStatus).toHaveBeenCalledTimes(1));
    expect(mocks.listApiKeys).not.toHaveBeenCalled();
  });

  it("does not repeat profile reads when an Activity pane resumes", async () => {
    const queryClient = new QueryClient();
    const view = render(pageTree(queryClient));
    await waitFor(() => expect(mocks.mfaStatus).toHaveBeenCalledTimes(1));

    view.rerender(pageTree(queryClient, "hidden"));
    view.rerender(pageTree(queryClient, "visible"));

    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(mocks.me).toHaveBeenCalledTimes(1);
    expect(mocks.depts).toHaveBeenCalledTimes(1);
    expect(mocks.roles).toHaveBeenCalledTimes(1);
    expect(mocks.security).toHaveBeenCalledTimes(1);
    expect(mocks.mfaStatus).toHaveBeenCalledTimes(1);
  });
});
