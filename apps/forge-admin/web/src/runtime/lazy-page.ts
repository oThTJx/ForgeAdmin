import { createElement, type ComponentType } from "react";

type LazyPageStatus = "idle" | "loading" | "ready" | "error";

export type LazyPage = {
  Component: ComponentType;
  /** Resolves only after the page component itself is ready to render. */
  preload: () => Promise<void>;
};

const RETRY = Symbol("forge.lazy-page.retry");
type RetryableComponent = ComponentType & { [RETRY]?: () => void };

/**
 * Route-sized lazy page with an explicit preload hook.
 *
 * React.lazy invokes its loader on first render, so awaiting a separate
 * prefetch promise still leaves one Suspense frame before the payload resolves.
 * This keeps the resolved component in the same closure as the preloader; once
 * preload resolves, the next render can commit the real page synchronously.
 */
export function createLazyPage(
  loader: () => Promise<ComponentType>,
): LazyPage {
  let status: LazyPageStatus = "idle";
  let resolved: ComponentType | null = null;
  let failure: unknown = null;
  let pending: Promise<void> | null = null;

  const preload = (): Promise<void> => {
    if (status === "ready") return Promise.resolve();
    if (status === "loading" && pending) return pending;

    status = "loading";
    failure = null;
    let loaded: Promise<ComponentType>;
    try {
      loaded = loader();
    } catch (error) {
      failure = error;
      status = "error";
      return Promise.reject(error);
    }
    pending = loaded
      .then((component) => {
        resolved = component;
        status = "ready";
      })
      .catch((error: unknown) => {
        failure = error;
        status = "error";
        pending = null;
        throw error;
      });
    return pending;
  };

  function Component(props: Record<string, unknown>) {
    if (status === "ready" && resolved) {
      return createElement(resolved, props);
    }
    if (status === "error") {
      throw failure;
    }
    throw preload();
  }

  (Component as RetryableComponent)[RETRY] = () => {
    if (status !== "error") return;
    failure = null;
    pending = null;
    status = "idle";
  };

  Component.displayName = "PreloadedPage";
  return { Component, preload };
}

/**
 * Clears a failed route chunk so the next mount can invoke its loader again.
 * Runtime page failures remain untouched; remounting is enough for those.
 */
export function retryComponent(component: ComponentType): void {
  (component as RetryableComponent)[RETRY]?.();
}
