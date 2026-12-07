import { Component, Suspense, type ComponentType, type ErrorInfo, type ReactNode } from "react";
import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createLazyPage, retryComponent } from "../../src/shell/lazy-page";

describe("createLazyPage", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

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

  it("lets the error boundary retry a failed chunk load", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    const loader = vi
      .fn<() => Promise<ComponentType>>()
      .mockRejectedValueOnce(new Error("chunk unavailable"))
      .mockResolvedValueOnce(function RecoveredPage() {
        return <div>Recovered page</div>;
      });
    const page = createLazyPage(loader);
    await expect(page.preload()).rejects.toThrow("chunk unavailable");

    class Boundary extends Component<{ children: ReactNode }, { error: Error | null }> {
      state = { error: null };

      static getDerivedStateFromError(error: Error) {
        return { error };
      }

      componentDidCatch(_error: Error, _info: ErrorInfo) {}

      render() {
        if (this.state.error) {
          return (
            <button
              type="button"
              onClick={() => {
                retryComponent(page.Component);
                this.setState({ error: null });
              }}
            >
              Retry page
            </button>
          );
        }
        return this.props.children;
      }
    }

    render(
      <Boundary>
        <Suspense fallback={<div>Loading fallback</div>}>
          <page.Component />
        </Suspense>
      </Boundary>,
    );

    fireEvent.click(screen.getByRole("button", { name: "Retry page" }));
    expect(await screen.findByText("Recovered page")).toBeTruthy();
    expect(loader).toHaveBeenCalledTimes(2);
  });
});
