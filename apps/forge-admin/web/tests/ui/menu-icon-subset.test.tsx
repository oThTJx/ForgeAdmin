import { render, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ICON_SUBSET } from "@/ui/icon-subset.generated";

const ensureSpy = vi.fn<(prefixes?: string[]) => Promise<void>>(
  async () => undefined,
);

vi.mock("@/ui/icon-collections", async () => {
  const actual = await vi.importActual<typeof import("@/ui/icon-collections")>(
    "@/ui/icon-collections",
  );
  return {
    ...actual,
    ensureIconCollections: (prefixes?: string[]) => ensureSpy(prefixes),
    collectionsReady: () => false,
  };
});

describe("MenuIcon subset", () => {
  beforeEach(() => {
    ensureSpy.mockClear();
  });

  it("covers every Rust-seeded menu icon plus fallbacks", () => {
    const required = [
      "ri:dashboard-line",
      "ri:folder-line",
      "ri:error-warning-line",
      "lucide:circle-question-mark",
    ];
    for (const id of required) {
      expect(ICON_SUBSET[id]?.body).toBeTruthy();
    }
    expect(Object.keys(ICON_SUBSET).length).toBeGreaterThanOrEqual(40);
  });

  it("renders a seeded menu icon without loading full collections", async () => {
    const { MenuIcon } = await import("@/ui/icon");
    render(<MenuIcon icon="ri:dashboard-line" />);
    await waitFor(() => {
      expect(document.querySelector("svg")).toBeTruthy();
    });
    expect(ensureSpy).not.toHaveBeenCalled();
  });

  it("loads the matching pack for icons outside the subset", async () => {
    const { MenuIcon } = await import("@/ui/icon");
    render(<MenuIcon icon="ri:emotion-happy-line" />);
    await waitFor(() => {
      expect(ensureSpy).toHaveBeenCalled();
    });
    expect(ensureSpy).toHaveBeenCalledWith(["ri"]);
  });
});
