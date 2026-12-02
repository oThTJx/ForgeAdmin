import type { FieldEditor, SelectOption } from "@forge/admin-core";
import { client } from "./forge-client";

const cache = new Map<string, Promise<SelectOption[]>>();

export function loadOptions(editor: FieldEditor | undefined): Promise<SelectOption[]> {
  if (!editor || editor.type !== "asyncSelect" || !editor.endpoint) return Promise.resolve([]);
  const key = `${editor.endpoint}|${editor.labelField ?? ""}|${editor.valueField ?? "id"}`;
  let pending = cache.get(key);
  if (!pending) {
    pending = client.get<{ data: unknown[] }>(`${editor.endpoint}?_limit=200`).then((body) =>
      (body.data ?? []).map((item) => {
        if (typeof item === "string") return { label: item, value: item };
        const row = item as Record<string, unknown>;
        const value = editor.valueField ? row[editor.valueField] : row.id;
        const label = editor.labelField ? row[editor.labelField] : value;
        return {
          value: (value ?? "") as string | number,
          label: label == null ? String(value ?? "") : String(label),
        };
      }),
    );
    pending.catch(() => cache.delete(key));
    cache.set(key, pending);
  }
  return pending;
}

export function clearOptionCache() {
  cache.clear();
}
