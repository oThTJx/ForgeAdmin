export type UploadTarget = {
  url: string;
  method: string;
  headers: Record<string, string>;
};

export type UploadFailure = {
  status: number;
  aborted: boolean;
  body?: string;
  timedOut?: boolean;
};

async function blobBytes(blob: Blob): Promise<ArrayBuffer> {
  if (typeof blob.arrayBuffer === "function") {
    try {
      return await blob.arrayBuffer();
    } catch {
      // jsdom may expose a non-functional arrayBuffer(); fall through.
    }
  }
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result as ArrayBuffer);
    reader.onerror = () => reject(reader.error ?? new Error("failed to read upload bytes"));
    reader.readAsArrayBuffer(blob);
  });
}

function canDigestSha256(): boolean {
  return typeof globalThis.crypto?.subtle?.digest === "function";
}

/**
 * SHA-256 hex digest for upload intent integrity declaration.
 * Returns null when WebCrypto is unavailable (non-secure contexts).
 */
export async function sha256Hex(file: Blob): Promise<string | null> {
  if (!canDigestSha256()) return null;
  try {
    const digest = await crypto.subtle.digest("SHA-256", await blobBytes(file));
    return Array.from(new Uint8Array(digest), (byte) =>
      byte.toString(16).padStart(2, "0"),
    ).join("");
  } catch {
    return null;
  }
}

function truncateBody(body: string, max = 240): string {
  const trimmed = body.trim().replace(/\s+/g, " ");
  if (trimmed.length <= max) return trimmed;
  return `${trimmed.slice(0, max)}…`;
}

export function uploadWithProgress(
  target: UploadTarget,
  file: File,
  onProgress: (ratio: number) => void,
): { promise: Promise<void>; abort: () => void } {
  const xhr = new XMLHttpRequest();
  const promise = new Promise<void>((resolve, reject) => {
    xhr.upload.onprogress = (event) => {
      if (event.lengthComputable && event.total > 0) {
        onProgress(event.loaded / event.total);
      }
    };
    xhr.onload = () => {
      if (xhr.status >= 200 && xhr.status < 300) {
        resolve();
        return;
      }
      reject({
        status: xhr.status,
        aborted: false,
        body: xhr.responseText || undefined,
      } satisfies UploadFailure);
    };
    xhr.onerror = () => {
      reject({ status: 0, aborted: false } satisfies UploadFailure);
    };
    xhr.onabort = () => {
      reject({ status: 0, aborted: true } satisfies UploadFailure);
    };
    xhr.ontimeout = () => {
      reject({ status: 0, aborted: false, timedOut: true } satisfies UploadFailure);
    };
    xhr.timeout = 10 * 60 * 1000;
    xhr.open(target.method, target.url);
    for (const [name, value] of Object.entries(target.headers)) {
      xhr.setRequestHeader(name, value);
    }
    xhr.withCredentials = false;
    xhr.send(file);
  });
  return {
    promise,
    abort: () => xhr.abort(),
  };
}

export function describeUploadFailure(
  delivery: string,
  failure: UploadFailure,
): "files.uploadCancelled" | "files.uploadCorsHint" | "files.uploadFailed" {
  if (failure.aborted) return "files.uploadCancelled";
  if (failure.status === 0 && delivery === "direct") return "files.uploadCorsHint";
  return "files.uploadFailed";
}

/** User-facing text for XHR upload failures (status + optional server body). */
export function formatUploadFailureMessage(
  delivery: string,
  failure: UploadFailure,
  translate: (key: string) => string,
): string {
  if (failure.aborted) return translate("files.uploadCancelled");
  if (failure.timedOut) return translate("files.uploadTimedOut");
  if (failure.status === 0 && delivery === "direct") {
    return translate("files.uploadCorsHint");
  }
  if (failure.status === 0) return translate("files.uploadFailed");
  const body = failure.body ? truncateBody(failure.body) : "";
  if (body) return `${failure.status}: ${body}`;
  return `${translate("files.uploadFailed")} (${failure.status})`;
}

/** User-facing text for Admin API (`axios`) failures with status and server body. */
export function formatApiError(
  error: unknown,
  translate: (key: string) => string,
): string {
  const response = (
    error as { response?: { status?: number; data?: unknown } } | undefined
  )?.response;
  if (typeof response?.status === "number") {
    const data = response.data;
    const body =
      typeof data === "string"
        ? data
        : data == null
          ? ""
          : JSON.stringify(data);
    return body
      ? `${response.status}: ${truncateBody(body)}`
      : `${translate("files.uploadFailed")} (${response.status})`;
  }
  const message = (error as Error | undefined)?.message;
  return message || translate("files.uploadFailed");
}
