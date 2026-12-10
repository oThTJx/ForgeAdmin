/**
 * The one place the runtime asks "does this component key exist?" without
 * importing the registry.
 *
 * `runtime/registry.ts` imports every page module. Anything a page also imports
 * (menu state, prefetch, the shell manifest) therefore could not import the
 * registry back without creating a cycle. Instead the registry installs itself
 * here at load time and those modules query this handle.
 *
 * Before installation nothing is known, so `hasComponent` answers `true`: an
 * uninstalled runtime must not filter menus away. Tests that render a page
 * without the shell rely on that.
 */
export type ComponentRegistryLike = Record<string, unknown>;
export type ComponentPreloadersLike = Record<string, () => Promise<unknown>>;

export type RegistryHandle = {
  registry: ComponentRegistryLike;
  preloaders: ComponentPreloadersLike;
};

let handle: RegistryHandle | null = null;

/** Called by the generated registry when it loads. */
export function installRegistry(next: RegistryHandle): void {
  handle = next;
}

/** Test helper; also useful when a shell tears itself down. */
export function resetRegistry(): void {
  handle = null;
}

export function isRegistryInstalled(): boolean {
  return handle !== null;
}

export function hasComponent(componentKey: string): boolean {
  if (!handle) return true;
  return Boolean(handle.registry[componentKey]);
}

export function registeredComponentKeys(): string[] {
  return handle ? Object.keys(handle.registry) : [];
}

export function preloaderFor(
  componentKey: string,
): (() => Promise<unknown>) | undefined {
  return handle?.preloaders[componentKey];
}