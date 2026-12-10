import { isValidElement } from "react";
import { describe, expect, it } from "vitest";
import type { NavNode } from "@/core/menu/runtime";
import { toProRoutes } from "../../src/layout/pro-routes";

describe("admin menu routes", () => {
  it("passes a configured nested-menu icon through to the sider renderer", () => {
    const nav: NavNode[] = [
      {
        key: "dir:ops",
        title: "Operations",
        children: [
          {
            key: "/ops/kb",
            path: "/ops/kb",
            title: "Knowledge base",
            icon: "ri:book-open-line",
          },
        ],
      },
    ];

    const icon = toProRoutes(nav)[0]?.routes?.[0]?.icon;
    expect(isValidElement<{ icon?: string }>(icon)).toBe(true);
    expect(isValidElement<{ icon?: string }>(icon) && icon.props.icon).toBe(
      "ri:book-open-line",
    );
  });
});
