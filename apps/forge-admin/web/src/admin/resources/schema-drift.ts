/** Pure schema checksum compare (no shell / client imports — break cycles). */

export type SchemaDriftStatus = {
  matched: boolean;
  expected: string;
  actual: string | null;
  /** Present when `/admin/meta` could not be loaded or checksum was missing. */
  error?: string;
};

export function compareSchemaChecksum(
  expected: string,
  actual: string | null | undefined,
): SchemaDriftStatus {
  if (typeof actual !== "string" || actual.length === 0) {
    return {
      matched: false,
      expected,
      actual: null,
      error: "missing checksum",
    };
  }
  return {
    matched: actual === expected,
    expected,
    actual,
  };
}
