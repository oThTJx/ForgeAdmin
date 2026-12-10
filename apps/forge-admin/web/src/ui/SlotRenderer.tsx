import type { ComponentType, ReactNode } from "react";

export type UiSlot = {
  slot: string;
  component_key: string;
  order: number;
};

export type SlotComponentMap = Record<string, ComponentType>;

type Props = {
  slot: string;
  /** Schema / contribution slots (empty when the providing Module is stripped). */
  slots?: UiSlot[];
  /** Resolved React components keyed by component_key. */
  components?: SlotComponentMap;
  fallback?: ReactNode;
};

/**
 * Renders Module UI slots for a named mount point (e.g. `mall.order.detail`).
 * Missing component_key entries are skipped (fail soft for optional projections).
 */
export function SlotRenderer({
  slot,
  slots = [],
  components = {},
  fallback = null,
}: Props) {
  const mounts = slots
    .filter((s) => s.slot === slot)
    .slice()
    .sort((a, b) => a.order - b.order || a.component_key.localeCompare(b.component_key));

  if (mounts.length === 0) {
    return <>{fallback}</>;
  }

  return (
    <>
      {mounts.map((m) => {
        const Comp = components[m.component_key];
        if (!Comp) {
          return null;
        }
        return <Comp key={`${m.slot}:${m.component_key}:${m.order}`} />;
      })}
    </>
  );
}
