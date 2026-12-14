export type Translate = (key: string) => string;

/**
 * Translated label for a status value. Falls back to a readable form of the
 * raw value when a dictionary entry is missing.
 */
export function statusLabel(t: Translate, prefix: string, value: string): string {
  const key = `${prefix}.statusValues.${value}`;
  const label = t(key);
  return label === key ? value.replaceAll("_", " ") : label;
}

export function statusOptions(
  t: Translate,
  prefix: string,
  values: readonly string[],
) {
  return values.map((value) => ({ value, label: statusLabel(t, prefix, value) }));
}
