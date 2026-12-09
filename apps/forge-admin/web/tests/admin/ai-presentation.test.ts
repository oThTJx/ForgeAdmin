import { describe, expect, it } from "vitest";
import {
  formatCostMicros,
  formatTokenCount,
  operationLabelKey,
  statusPresentation,
} from "@/admin/modules/ai/presentation";

describe("AI presentation helpers", () => {
  it("maps internal operation values to stable i18n keys", () => {
    expect(operationLabelKey("chat")).toBe("ai.operationLabel.chat");
    expect(operationLabelKey("image_generation")).toBe(
      "ai.operationLabel.image_generation",
    );
    expect(operationLabelKey("custom-operation")).toBe("ai.operationLabel.other");
  });

  it("maps status values to one visual vocabulary", () => {
    expect(statusPresentation("ok")).toMatchObject({
      tone: "success",
      labelKey: "ai.statusLabel.ready",
    });
    expect(statusPresentation("Ready")).toMatchObject({
      tone: "success",
      labelKey: "ai.statusLabel.ready",
    });
    expect(statusPresentation("Contract first")).toMatchObject({
      tone: "info",
      labelKey: "ai.statusLabel.contractFirst",
    });
    expect(statusPresentation("outcome_unknown")).toMatchObject({
      tone: "warning",
      labelKey: "ai.statusLabel.outcomeUnknown",
    });
    expect(statusPresentation("unknown")).toMatchObject({
      tone: "neutral",
      labelKey: "ai.statusLabel.unknown",
    });
    expect(statusPresentation("conformance")).toMatchObject({
      tone: "warning",
      labelKey: "ai.statusLabel.needsConformance",
    });
    expect(statusPresentation("failed")).toMatchObject({
      tone: "danger",
      labelKey: "ai.statusLabel.failed",
    });
  });

  it("formats operator-facing numbers without changing stored units", () => {
    expect(formatTokenCount(999)).toBe("999");
    expect(formatTokenCount(12_500)).toBe("12.5K");
    expect(formatTokenCount(2_400_000)).toBe("2.4M");
    expect(formatCostMicros(0)).toBe("$0.0000");
    expect(formatCostMicros(12_500)).toBe("$0.0125");
  });
});
