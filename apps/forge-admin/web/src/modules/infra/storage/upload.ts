export type UploadDelivery = "direct" | "api_proxy";

export type UploadTarget = {
  url: string;
  method: string;
  headers: Record<string, string>;
};

export type UploadFailure = {
  status: number;
  aborted: boolean;
};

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
      reject({ status: xhr.status, aborted: false } satisfies UploadFailure);
    };
    xhr.onerror = () => {
      reject({ status: 0, aborted: false } satisfies UploadFailure);
    };
    xhr.onabort = () => {
      reject({ status: 0, aborted: true } satisfies UploadFailure);
    };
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
