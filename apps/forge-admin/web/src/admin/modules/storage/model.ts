import type { EffectiveUploadPolicy, StorageFormat } from "./types";

const MIB = 1024 * 1024;

export function mibToBytes(mib: number): number {
  return Math.round(mib * MIB);
}

export function bytesToMiB(bytes: number): number {
  return bytes / MIB;
}

export function formatsAllowedByPolicy(
  formats: StorageFormat[],
  allowedFormats: ReadonlyArray<string>,
): StorageFormat[] {
  const allowed = new Set(allowedFormats.map(String));
  return formats.filter((format) => allowed.has(String(format.id)));
}

export function acceptedExtensions(formats: StorageFormat[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const format of formats) {
    for (const extension of format.extensions) {
      const normalized = extension.trim().replace(/^\./, "").toLowerCase();
      if (!normalized || seen.has(normalized)) continue;
      seen.add(normalized);
      out.push(`.${normalized}`);
    }
  }
  return out;
}

export function formatMiBLabel(bytes: number): string {
  const mib = bytesToMiB(bytes);
  return Number.isInteger(mib) ? String(mib) : mib.toFixed(1);
}

export function formatForFilename(
  formats: StorageFormat[],
  filename: string,
): StorageFormat | undefined {
  const extension = filename.includes(".")
    ? filename.slice(filename.lastIndexOf(".") + 1).toLowerCase()
    : "";
  if (!extension) return undefined;
  return formats.find((format) =>
    format.extensions.some((item) => item.replace(/^\./, "").toLowerCase() === extension),
  );
}

export function validateCandidateFile(
  file: Pick<File, "name" | "size">,
  policy: Pick<EffectiveUploadPolicy, "max_file_bytes" | "allowed_formats">,
  formats: StorageFormat[],
): string | null {
  const format = formatForFilename(formats, file.name);
  if (!format) {
    return "unsupported format";
  }
  if (!policy.allowed_formats.map(String).includes(String(format.id))) {
    return "unsupported format";
  }
  if (file.size > policy.max_file_bytes) {
    return "file too large";
  }
  return null;
}
