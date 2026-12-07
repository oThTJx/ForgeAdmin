import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { App, ConfigProvider } from "antd";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useState } from "react";
import { FilterSurface } from "../../src/layout/compact/FilterSurface";

afterEach(() => cleanup());

function Harness({
  onApply,
  onReset,
}: {
  onApply: () => void;
  onReset: () => void;
}) {
  const [open, setOpen] = useState(false);
  return (
    <FilterSurface
      compact
      activeCount={2}
      open={open}
      onOpenChange={setOpen}
      onApply={onApply}
      onReset={onReset}
      filtersLabel="Filters"
      applyLabel="Apply"
      resetLabel="Reset"
    >
      <div>Status field</div>
    </FilterSurface>
  );
}

describe("FilterSurface", () => {
  it("returns nothing on desktop", () => {
    const { container } = render(
      <FilterSurface
        compact={false}
        activeCount={0}
        open={false}
        onOpenChange={() => undefined}
        onApply={() => undefined}
        onReset={() => undefined}
      >
        <div>hidden</div>
      </FilterSurface>,
    );
    expect(container.textContent).toBe("");
  });

  it("opens a drawer and applies filters on compact", async () => {
    const onApply = vi.fn();
    const onReset = vi.fn();
    render(
      <ConfigProvider>
        <App>
          <Harness onApply={onApply} onReset={onReset} />
        </App>
      </ConfigProvider>,
    );

    fireEvent.click(screen.getByRole("button", { name: /Filters/i }));
    expect(await screen.findByText("Status field")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Apply" }));
    expect(onApply).toHaveBeenCalled();
  });
});
