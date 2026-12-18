import { render, screen, waitFor } from "@testing-library/react";
import { ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { beforeAll, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";

const get = vi.fn(async (path: string) => {
  if (path === "/auth/login-config") {
    return { captcha_required: false, oidc_enabled: true };
  }
  throw new Error(`unexpected GET ${path}`);
});

vi.mock("@/runtime/forge-client", () => ({
  client: { get: (path: string) => get(path) },
  authApi: {},
}));

vi.mock("@/runtime/auth/auth-provider", () => ({
  useAuth: () => ({ login: vi.fn(), logout: vi.fn() }),
}));

vi.mock("react-router", () => ({
  useNavigate: () => vi.fn(),
}));

import { LoginPage } from "../../src/app/routes/login";

describe("LoginPage federated entry", () => {
  beforeAll(() => {
    // antd probes matchMedia; jsdom does not implement it.
    Object.defineProperty(window, "matchMedia", {
      writable: true,
      value: (query: string) => ({
        matches: false,
        media: query,
        onchange: null,
        addListener: () => {},
        removeListener: () => {},
        addEventListener: () => {},
        removeEventListener: () => {},
        dispatchEvent: () => false,
      }),
    });
  });

  it("shows the identity-provider button when the server enables OIDC", async () => {
    render(
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <LoginPage />
        </ConfigProvider>
      </I18nextProvider>,
    );
    await waitFor(() => {
      expect(get).toHaveBeenCalledWith("/auth/login-config");
    });
    expect(
      await screen.findByRole("button", { name: /identity provider/i }),
    ).toBeTruthy();
  });
});
