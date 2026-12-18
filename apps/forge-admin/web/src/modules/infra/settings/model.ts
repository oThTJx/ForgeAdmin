import type { SettingsEntry } from "./api";

/** Display title of a settings entry, falling back to its key. */
export function settingsEntryTitle(entry: SettingsEntry): string {
  return entry.title_i18n["zh-CN"] ?? entry.title_i18n["en-US"] ?? entry.key;
}
