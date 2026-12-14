import { describe, expect, it } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { SlotRenderer, type UiSlot } from "@/ui/SlotRenderer";

function SlotStub() {
  return createElement("div", { "data-testid": "widget" }, "widget");
}

describe("SlotRenderer", () => {
  it("renders a contributed slot component", () => {
    const slots: UiSlot[] = [
      {
        slot: "demo.record.detail",
        component_key: "demo.widget",
        order: 10,
      },
    ];
    const html = renderToStaticMarkup(
      createElement(SlotRenderer, {
        slot: "demo.record.detail",
        slots: slots,
        components: {
          "demo.widget": SlotStub,
        },
      }),
    );
    expect(html).toContain("widget");
  });

  it("renders nothing when no slot is contributed", () => {
    const html = renderToStaticMarkup(
      createElement(SlotRenderer, {
        slot: "demo.record.detail",
        slots: [],
        components: {
          "demo.widget": SlotStub,
        },
      }),
    );
    expect(html).toBe("");
  });
});
