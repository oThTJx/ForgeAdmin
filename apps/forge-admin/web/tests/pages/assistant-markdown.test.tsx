import { cleanup, render, screen } from "@testing-library/react";
import { ConfigProvider } from "antd";
import { afterEach, describe, expect, it, vi } from "vitest";
import { MarkdownMessage } from "../../src/modules/ops/assistant/MarkdownMessage";
import {
  AssistantSurfaceState,
  composerDisabledForSurface,
} from "../../src/modules/ops/assistant/AssistantSurfaceState";

afterEach(cleanup);

describe("MarkdownMessage", () => {
  it("renders bold and fenced code", () => {
    const { container } = render(
      <ConfigProvider>
        <MarkdownMessage text={"**bold**\n\n```js\nconst x = 1;\n```"} />
      </ConfigProvider>,
    );
    expect(container.querySelector("strong")?.textContent).toBe("bold");
    expect(container.querySelector("code")?.textContent).toContain("const x = 1;");
  });

  it("does not execute raw HTML or javascript links", () => {
    const { container } = render(
      <ConfigProvider>
        <MarkdownMessage
          text={'<script>alert(1)</script>\n\n[x](javascript:alert(1))\n\n[ok](https://example.com)'}
        />
      </ConfigProvider>,
    );
    expect(container.querySelector("script")).toBeNull();
    expect(container.textContent).toContain("alert(1)");
    const links = Array.from(container.querySelectorAll("a"));
    expect(links.every((a) => !(a.getAttribute("href") ?? "").startsWith("javascript:"))).toBe(
      true,
    );
    expect(
      links.some((a) => (a.getAttribute("href") ?? "").startsWith("https://example.com")),
    ).toBe(true);
  });
});

describe("AssistantSurfaceState", () => {
  it("shows welcome empty state", () => {
    render(
      <ConfigProvider>
        <AssistantSurfaceState
          kind="empty"
          welcomeLabel="Welcome home"
          loadingLabel="Loading"
          failedLabel="Failed"
          retryLabel="Retry"
          offlineLabel="Offline"
          onRetry={() => undefined}
        />
      </ConfigProvider>,
    );
    expect(screen.getByTestId("assistant-surface-empty").textContent).toContain(
      "Welcome home",
    );
  });

  it("shows failed state with retry", () => {
    const onRetry = vi.fn();
    render(
      <ConfigProvider>
        <AssistantSurfaceState
          kind="failed"
          welcomeLabel="Welcome"
          loadingLabel="Loading"
          failedLabel="Run failed"
          retryLabel="Retry"
          offlineLabel="Offline"
          onRetry={onRetry}
        />
      </ConfigProvider>,
    );
    expect(screen.getByTestId("assistant-surface-failed").textContent).toContain(
      "Run failed",
    );
    screen.getByTestId("assistant-surface-retry").click();
    expect(onRetry).toHaveBeenCalledTimes(1);
  });

  it("disables send while offline and shows offline banner", () => {
    expect(composerDisabledForSurface("offline")).toBe(true);
    expect(composerDisabledForSurface("streaming")).toBe(false);
    render(
      <ConfigProvider>
        <AssistantSurfaceState
          kind="offline"
          welcomeLabel="Welcome"
          loadingLabel="Loading"
          failedLabel="Failed"
          retryLabel="Retry"
          offlineLabel="You are offline"
          onRetry={() => undefined}
        />
      </ConfigProvider>,
    );
    expect(screen.getByTestId("assistant-surface-offline").textContent).toContain(
      "You are offline",
    );
  });
});
