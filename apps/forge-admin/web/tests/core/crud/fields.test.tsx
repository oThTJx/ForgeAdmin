import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import { ConfigProvider } from "antd";
import type { ReactNode } from "react";
import { I18nextProvider } from "react-i18next";
import { describe, expect, it, beforeAll } from "vitest";
import {
  EditorField,
  NumberField,
  SelectField,
  SwitchField,
  TextField,
} from "@/core/crud/fields";
import { bindCrudComponentKeys, bindCrudHttp } from "@/core/crud/http";
import type { ColumnDef } from "@/core/resources/resource-registry";
import i18n from "@/core/i18n";
import { createAdminApiClient } from "@/core/http/client";

beforeAll(async () => {
  await i18n.changeLanguage("zh-CN");
  bindCrudHttp(
    createAdminApiClient({
      fetchImpl: async () =>
        new Response(JSON.stringify({ data: [] }), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        }),
    }),
  );
  bindCrudComponentKeys(["dashboard", "system.users"]);
});

function wrap(ui: ReactNode) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>{ui}</ConfigProvider>
      </I18nextProvider>
    </QueryClientProvider>,
  );
}

describe("crud editor fields", () => {
  it("renders a plain text input by default", () => {
    wrap(<TextField value="alice" onChange={() => undefined} />);
    expect(screen.getByDisplayValue("alice")).toBeTruthy();
  });

  it("renders a number input with min/precision", () => {
    wrap(
      <NumberField
        editor={{ type: "number", min: 0, precision: 0 }}
        value={3}
        onChange={() => undefined}
      />,
    );
    expect(screen.getByDisplayValue("3")).toBeTruthy();
  });

  it("renders a select from static options", () => {
    wrap(
      <SelectField
        editor={{
          type: "select",
          options: [
            { value: "a", label: "Alpha" },
            { value: "b", label: "Beta" },
          ],
        }}
        value="a"
        onChange={() => undefined}
      />,
    );
    expect(screen.getByText("Alpha")).toBeTruthy();
  });

  it("renders a switch from EditorField", () => {
    const column: ColumnDef = {
      key: "enabled",
      labelKey: "common.enabled",
      editor: { type: "switch" },
    };
    wrap(<EditorField column={column} checked onChange={() => undefined} />);
    expect(document.querySelector(".ant-switch")).toBeTruthy();
  });

  it("renders SwitchField directly", () => {
    wrap(<SwitchField checked={false} onChange={() => undefined} />);
    expect(document.querySelector(".ant-switch")).toBeTruthy();
  });
});
