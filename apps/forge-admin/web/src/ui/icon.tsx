import { addIcon, Icon } from "@iconify/react";
import { useEffect, useState, type CSSProperties } from "react";
import {
  collectionsReady,
  ensureIconCollections,
  FALLBACK_BY_PREFIX,
  iconPrefix,
  UNKNOWN_FALLBACK,
} from "@/ui/icon-collections";
import { ICON_SUBSET } from "@/ui/icon-subset.generated";

export type MenuIconProps = {
  icon?: string | null;
  className?: string;
  style?: CSSProperties;
  width?: number | string;
  height?: number | string;
};

let subsetInstalled = false;

function installIconSubset() {
  if (subsetInstalled) return;
  for (const [id, data] of Object.entries(ICON_SUBSET)) {
    addIcon(id, data);
  }
  subsetInstalled = true;
}

installIconSubset();

export function MenuIcon({
  icon,
  className,
  style,
  width = "1em",
  height = "1em",
}: MenuIconProps) {
  const prefix = iconPrefix(icon) ?? "ri";
  const resolved =
    icon && iconPrefix(icon)
      ? icon
      : (FALLBACK_BY_PREFIX[prefix] ?? UNKNOWN_FALLBACK);
  const inSubset = Object.prototype.hasOwnProperty.call(ICON_SUBSET, resolved);
  const [ready, setReady] = useState(inSubset || collectionsReady());

  useEffect(() => {
    if (inSubset) {
      setReady(true);
      return;
    }
    // Custom / operator-chosen icons fall back to the full pack (picker path).
    let cancelled = false;
    void ensureIconCollections([prefix]).then(() => {
      if (!cancelled) setReady(true);
    });
    return () => {
      cancelled = true;
    };
  }, [inSubset, prefix]);

  if (!ready) {
    return (
      <span
        className={className}
        style={{
          display: "inline-block",
          width,
          height,
          ...style,
        }}
        aria-hidden
      />
    );
  }

  return (
    <Icon
      icon={resolved}
      className={className}
      style={style}
      width={width}
      height={height}
      ssr={false}
    />
  );
}
