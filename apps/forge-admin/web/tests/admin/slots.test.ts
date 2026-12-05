import { describe, expect, it } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { SlotRenderer, type UiSlot } from "../../src/admin/slots/SlotRenderer";

function CommissionStub() {
  return createElement("div", { "data-testid": "commission" }, "commission");
}

describe("SlotRenderer", () => {
  it("renders distribution commission only when the slot is contributed", () => {
    const withDist: UiSlot[] = [
      {
        slot: "mall.order.detail",
        component_key: "biz.distribution.commission",
        order: 10,
      },
    ];
    const html = renderToStaticMarkup(
      createElement(SlotRenderer, {
        slot: "mall.order.detail",
        slots: withDist,
        components: {
          "biz.distribution.commission": CommissionStub,
        },
      }),
    );
    expect(html).toContain("commission");
  });

  it("renders nothing for mall.order.detail when distribution slots are absent", () => {
    const html = renderToStaticMarkup(
      createElement(SlotRenderer, {
        slot: "mall.order.detail",
        slots: [],
        components: {
          "biz.distribution.commission": CommissionStub,
        },
      }),
    );
    expect(html).toBe("");
  });
});
