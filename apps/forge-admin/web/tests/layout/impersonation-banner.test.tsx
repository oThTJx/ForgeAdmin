import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ImpersonationBanner } from "@/layout/ImpersonationBanner";

const identity = vi.hoisted(() => ({
  data: undefined as
    | {
        impersonating?: boolean;
        impersonation?: {
          actor_user_id: string;
          reason: string;
          ticket: string;
          read_only: boolean;
          expires_at_unix: number;
        } | null;
      }
    | undefined,
}));

vi.mock("@/core/auth/identity", () => ({
  useIdentity: () => identity,
}));

describe("ImpersonationBanner", () => {
  it("renders ticket, reason and read-only state while impersonating", () => {
    identity.data = {
      impersonating: true,
      impersonation: {
        actor_user_id: "ops",
        reason: "排查支付回调",
        ticket: "T-42",
        read_only: true,
        expires_at_unix: 1_700_000_000,
      },
    };
    render(<ImpersonationBanner />);
    expect(screen.getByText(/T-42/)).toBeTruthy();
    expect(screen.getByText(/排查支付回调/)).toBeTruthy();
    expect(screen.getByText(/只读/)).toBeTruthy();
  });

  it("renders nothing for a normal session", () => {
    identity.data = { impersonating: false, impersonation: null };
    const { container } = render(<ImpersonationBanner />);
    expect(container.textContent).toBe("");
  });
});
