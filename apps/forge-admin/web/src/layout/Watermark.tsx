import { useIdentity } from "@/core/auth/identity";
import { useThemeSettings } from "@/runtime/theme-context";

/** Non-interactive content watermark (username + date). */
export function Watermark() {
  const { settings } = useThemeSettings();
  const { data: identity } = useIdentity<{ name?: string }>();
  if (!settings.watermark) return null;
  const label = `${identity?.name || "Forge"} · ${new Date().toLocaleDateString()}`;
  return (
    <div className="fa-watermark" aria-hidden>
      {Array.from({ length: 24 }).map((_, index) => (
        <span key={index}>{label}</span>
      ))}
    </div>
  );
}
