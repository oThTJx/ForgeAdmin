import type { Locale } from "@/core/platform/types";


const BYTE_UNITS = ["B", "KB", "MB", "GB", "TB", "PB"] as const;

export function formatBytes(bytes: number | null | undefined, digits = 1): string {
  if (bytes == null || !Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const index = Math.min(BYTE_UNITS.length - 1, Math.floor(Math.log(bytes) / Math.log(1024)));
  const value = bytes / 1024 ** index;
  return `${value.toFixed(index === 0 ? 0 : digits)} ${BYTE_UNITS[index]}`;
}

export function formatUptime(seconds: number | null | undefined): string {
  const secs = Math.max(0, Math.floor(seconds ?? 0));
  const days = Math.floor(secs / 86400);
  const hours = Math.floor((secs % 86400) / 3600);
  const minutes = Math.floor((secs % 3600) / 60);
  if (days > 0) return `${days}d ${hours}h ${minutes}m`;
  return `${hours}h ${minutes}m`;
}

export function percentUsed(used: number, total: number): number {
  if (!total) return 0;
  return Math.min(100, Math.round((used / total) * 1000) / 10);
}

export function formatDateTime(
  value: number | string | null | undefined,
  locale: Locale = "zh-CN",
): string {
  if (value == null || value === "") return "-";
  const date = typeof value === "number" ? new Date(value < 1e12 ? value * 1000 : value) : new Date(value);
  if (Number.isNaN(date.getTime())) return String(value);
  return new Intl.DateTimeFormat(locale, {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  }).format(date);
}

export function formatUnix(value: number | null | undefined, locale: Locale = "zh-CN"): string {
  return value ? formatDateTime(value, locale) : "-";
}

export function formatNumber(value: number | null | undefined, locale: Locale = "zh-CN"): string {
  if (value == null || !Number.isFinite(value)) return "0";
  return new Intl.NumberFormat(locale).format(value);
}

/** Compact "2m ago" used by dashboards; falls back to absolute after a day. */
export function timeAgo(unixSeconds: number | null | undefined, locale: Locale = "zh-CN"): string {
  if (!unixSeconds) return "-";
  const diff = Math.max(0, Math.floor(Date.now() / 1000) - unixSeconds);
  if (diff < 60) return locale === "zh-CN" ? "刚刚" : "just now";
  if (diff < 3600) {
    const m = Math.floor(diff / 60);
    return locale === "zh-CN" ? `${m} 分钟前` : `${m}m ago`;
  }
  if (diff < 86400) {
    const h = Math.floor(diff / 3600);
    return locale === "zh-CN" ? `${h} 小时前` : `${h}h ago`;
  }
  return formatUnix(unixSeconds, locale);
}
