export const CONSOLE_KEYS: readonly string[];
export const RESOURCE_COMPONENT_MAP: Record<string, string>;
export function deriveActiveKeys(doc: {
  resources?: ReadonlyArray<Record<string, unknown>>;
  slots?: ReadonlyArray<Record<string, unknown>>;
  compiled_modules?: readonly string[];
  compiled_features?: readonly string[];
}): string[];
