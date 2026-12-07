import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ResourceListBody } from "../../src/layout/compact/ResourceListBody";

afterEach(() => cleanup());

describe("ResourceListBody", () => {
  it("renders title/meta and toggles selection", () => {
    const onSelectChange = vi.fn();
    render(
      <ResourceListBody
        rowKey={(row) => String(row.id)}
        rows={[{ id: "1", name: "Ada", status: "active" }]}
        fieldsForRow={(row) => [
          { key: "name", label: "Name", value: String(row.name), role: "title" },
          { key: "status", label: "Status", value: String(row.status), role: "meta" },
        ]}
        selectable
        selectedKeys={[]}
        onSelectChange={onSelectChange}
        batchBar={<span>Batch</span>}
      />,
    );

    expect(screen.getByText("Ada")).toBeTruthy();
    expect(screen.getByText("active")).toBeTruthy();
    fireEvent.click(screen.getByRole("checkbox"));
    expect(onSelectChange).toHaveBeenCalledWith(["1"]);
  });
});
