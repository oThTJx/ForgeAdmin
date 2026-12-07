import { Suspense, type ComponentType } from "react";
import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { createLazyPage } from "../../src/shell/lazy-page";

describe("createLazyPage", () => {
  it("renders synchronously after preload resolves instead of showing the Suspense fallback", async () => {
    let resolvePage!: (component: ComponentType) => void;
    const loader = vi.fn(
      () =>
        new Promise<ComponentType>((resolve) => {
          resolvePage = resolve;
        }),
    );
    const page = createLazyPage(loader);

    const preloading = page.preload();
    expect(loader).toHaveBeenCalledTimes(1);
    resolvePage(function ReadyPage() {
      return <div>Ready page</div>;
    });
    await preloading;

    render(
      <Suspense fallback={<div>Loading fallback</div>}>
        <page.Component />
      </Suspense>,
    );

    expect(screen.getByText("Ready page")).toBeTruthy();
    expect(screen.queryByText("Loading fallback")).toBeNull();
  });
});
