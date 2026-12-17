import { describe, expect, it } from "vitest";
import {
  decodeParamForm,
  encodeParamForm,
  parseExtraJson,
  supportsThinking,
} from "../../src/modules/infra/ai/params";

describe("AI param helpers", () => {
  it("encodes thinking and scalars; omits empty forms", () => {
    expect(encodeParamForm({})).toBeUndefined();
    expect(
      encodeParamForm({
        temperature: 0.4,
        max_output_tokens: 2048,
        thinking_enabled: true,
        thinking_effort: "high",
        extra_json: '{"foo":1}',
      }),
    ).toEqual({
      temperature: 0.4,
      max_output_tokens: 2048,
      reasoning: { enabled: true, effort: "high" },
      extra: { foo: 1 },
    });
    expect(encodeParamForm({ thinking_mode: "off" })).toEqual({
      reasoning: { enabled: false },
    });
    expect(encodeParamForm({ thinking_mode: "inherit" })).toBeUndefined();
  });

  it("decodes object reasoning into the thinking form", () => {
    const form = decodeParamForm({
      temperature: 0.2,
      reasoning: { enabled: true, effort: "medium" },
      extra: { a: 1 },
    });
    expect(form.thinking_mode).toBe("on");
    expect(form.thinking_enabled).toBe(true);
    expect(form.thinking_effort).toBe("medium");
    expect(form.temperature).toBe(0.2);
    expect(JSON.parse(form.extra_json ?? "{}")).toEqual({ a: 1 });
  });

  it("rejects invalid or reserved extra json", () => {
    expect(parseExtraJson("{").ok).toBe(false);
    expect(parseExtraJson("[1]").ok).toBe(false);
    expect(parseExtraJson('{"model":"x"}').ok).toBe(false);
    expect(parseExtraJson('{"ok":true}')).toEqual({
      ok: true,
      value: { ok: true },
    });
  });

  it("limits thinking UI to chat", () => {
    expect(supportsThinking("chat")).toBe(true);
    expect(supportsThinking("embedding")).toBe(false);
  });
});
