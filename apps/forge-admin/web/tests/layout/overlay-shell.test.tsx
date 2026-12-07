import { cleanup, render, screen } from "@testing-library/react";
import { App, ConfigProvider } from "antd";
import { afterEach, describe, expect, it } from "vitest";
import { OverlayShell } from "../../src/layout/compact/OverlayShell";

afterEach(() => cleanup());

describe("OverlayShell", () => {
  it("renders a compact form drawer at full viewport width", () => {
    const { container } = render(
      <ConfigProvider>
        <App>
          <OverlayShell
            compact
            kind="form"
            open
            title="Edit user"
            onClose={() => undefined}
            width={560}
            footer={<button type="button">Save</button>}
          >
            <div>Form body</div>
          </OverlayShell>
        </App>
      </ConfigProvider>,
    );

    expect(screen.getByText("Form body")).toBeTruthy();
    expect(screen.getByText("Edit user")).toBeTruthy();
    expect(document.querySelector(".fa-overlay-shell.is-compact")).toBeTruthy();
    expect(document.querySelector(".fa-overlay-footer.is-compact")).toBeTruthy();
    void container;
  });
});
