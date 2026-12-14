import { describe, expect, it } from "vitest";
import { statusLabel, statusOptions } from "@/core/platform/status";

const dict: Record<string, string> = {
  "mall.statusValues.on_sale": "在售",
};

const t = (key: string) => dict[key] ?? key;

describe("status labels", () => {
  it("translates known status values", () => {
    expect(statusLabel(t, "mall", "on_sale")).toBe("在售");
  });

  it("falls back to a readable raw value", () => {
    expect(statusLabel(t, "mall", "unknown_state")).toBe("unknown state");
  });

  it("builds translated options", () => {
    expect(statusOptions(t, "mall", ["on_sale", "draft"])).toEqual([
      { value: "on_sale", label: "在售" },
      { value: "draft", label: "draft" },
    ]);
  });
});
