import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { App, ConfigProvider } from "antd";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ActionOverflow } from "../../src/layout/compact/ActionOverflow";

afterEach(() => cleanup());

function renderOverflow(compact: boolean) {
  const onCreate = vi.fn();
  const onExport = vi.fn();
  render(
    <ConfigProvider>
      <App>
        <ActionOverflow
          compact={compact}
          actions={[
            { key: "create", priority: "primary", label: "New", onClick: onCreate },
            { key: "export", priority: "secondary", label: "Export", onClick: onExport },
          ]}
          moreLabel="More"
        />
      </App>
    </ConfigProvider>,
  );
  return { onCreate, onExport };
}

describe("ActionOverflow", () => {
  it("shows secondary inline on desktop", () => {
    renderOverflow(false);
    expect(screen.getByRole("button", { name: "New" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Export" })).toBeTruthy();
  });

  it("folds secondary into More on compact", async () => {
    const { onExport } = renderOverflow(true);
    expect(screen.getByRole("button", { name: "New" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Export" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "More" }));
    fireEvent.click(await screen.findByText("Export"));
    expect(onExport).toHaveBeenCalled();
  });
});
