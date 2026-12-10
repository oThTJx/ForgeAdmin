import { Icon } from "@iconify/react";
import { useEffect, useState, type CSSProperties } from "react";
import {
  collectionsReady,
  ensureIconCollections,
  FALLBACK_BY_PREFIX,
  iconPrefix,
  UNKNOWN_FALLBACK,
} from "@/ui/icon-collections";

export type MenuIconProps = {
  icon?: string | null;
  className?: string;
  style?: CSSProperties;
  width?: number | string;
  height?: number | string;
};

export function MenuIcon({
  icon,
  className,
  style,
  width = "1em",
  height = "1em",
}: MenuIconProps) {
  const [ready, setReady] = useState(collectionsReady());
  const prefix = iconPrefix(icon) ?? "ri";
  const resolved =
    icon && iconPrefix(icon)
      ? icon
      : (FALLBACK_BY_PREFIX[prefix] ?? UNKNOWN_FALLBACK);

  useEffect(() => {
    let cancelled = false;
    void ensureIconCollections(["ri", "lucide"]).then(() => {
      if (!cancelled) setReady(true);
    });
    return () => {
      cancelled = true;
    };
  }, []);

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
