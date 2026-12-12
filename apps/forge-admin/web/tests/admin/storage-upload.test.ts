import { afterEach, describe, expect, it, vi } from "vitest";
import { resolveUploadTarget } from "../../src/modules/infra/integrations/model";
import {
  describeUploadFailure,
  formatApiError,
  formatUploadFailureMessage,
  sha256Hex,
  uploadWithProgress,
} from "../../src/modules/infra/storage/upload";

describe("storage upload helpers", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("hashes file bytes as lowercase hex sha256", async () => {
    const hex = await sha256Hex(new Blob(["hello"]));
    expect(hex).toBe(
      "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
    );
  });

  it("omits sha256 when WebCrypto subtle is unavailable", async () => {
    vi.stubGlobal("crypto", {});
    expect(await sha256Hex(new Blob(["hello"]))).toBeNull();
  });

  it("resolves direct uploads without the admin base", () => {
    expect(
      resolveUploadTarget("/api", {
        delivery: "direct",
        url: "https://cdn.example.com/k?x=1",
        method: "PUT",
        headers: { "content-type": "image/png" },
      }),
    ).toEqual({
      url: "https://cdn.example.com/k?x=1",
      method: "PUT",
      headers: { "content-type": "image/png" },
    });
  });

  it("maps network failures to the CORS hint for direct uploads", () => {
    expect(describeUploadFailure("direct", { status: 0, aborted: false })).toBe(
      "files.uploadCorsHint",
    );
    expect(
      describeUploadFailure("api_proxy", { status: 0, aborted: false }),
    ).toBe("files.uploadFailed");
    expect(describeUploadFailure("direct", { status: 403, aborted: false })).toBe(
      "files.uploadFailed",
    );
    expect(describeUploadFailure("direct", { status: 0, aborted: true })).toBe(
      "files.uploadCancelled",
    );
  });

  it("surfaces status and server body for non-2xx uploads", () => {
    expect(
      formatUploadFailureMessage(
        "direct",
        { status: 403, aborted: false, body: "AccessDenied" },
        (key) => key,
      ),
    ).toBe("403: AccessDenied");
    expect(
      formatUploadFailureMessage(
        "api_proxy",
        { status: 400, aborted: false },
        (key) => (key === "files.uploadFailed" ? "Upload failed" : key),
      ),
    ).toBe("Upload failed (400)");
  });

  it("formats admin API errors with status and server body", () => {
    expect(
      formatApiError(
        { response: { status: 400, data: { message: "hash mismatch" } } },
        (key) => key,
      ),
    ).toBe('400: {"message":"hash mismatch"}');
    expect(formatApiError(new Error("network down"), (key) => key)).toBe(
      "network down",
    );
  });

  it("reports progress, applies headers, and resolves on 2xx", async () => {
    const headers: Array<[string, string]> = [];
    class FakeXhr {
      upload = {
        onprogress: null as
          | ((event: { lengthComputable: boolean; loaded: number; total: number }) => void)
          | null,
      };
      status = 0;
      responseText = "";
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      onabort: (() => void) | null = null;
      open(_method: string, _url: string) {}
      setRequestHeader(name: string, value: string) {
        headers.push([name, value]);
      }
      send() {
        this.upload.onprogress?.({ lengthComputable: true, loaded: 5, total: 10 });
        this.status = 200;
        this.onload?.();
      }
      abort() {}
    }
    vi.stubGlobal("XMLHttpRequest", FakeXhr);
    const ratios: number[] = [];
    await uploadWithProgress(
      {
        url: "/u",
        method: "PUT",
        headers: { "content-type": "image/png", "x-amz-acl": "private" },
      },
      new File(["x"], "a.png"),
      (ratio) => ratios.push(ratio),
    ).promise;
    expect(ratios).toContain(0.5);
    expect(headers).toEqual([
      ["content-type", "image/png"],
      ["x-amz-acl", "private"],
    ]);
  });

  it("rejects with status and body on non-2xx and supports abort", async () => {
    class FakeXhr {
      upload = { onprogress: null };
      status = 0;
      responseText = "";
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      onabort: (() => void) | null = null;
      open() {}
      setRequestHeader() {}
      send() {
        this.status = 403;
        this.responseText = '{"error":"signature mismatch"}';
        this.onload?.();
      }
      abort() {
        this.onabort?.();
      }
    }
    vi.stubGlobal("XMLHttpRequest", FakeXhr);
    await expect(
      uploadWithProgress(
        { url: "/u", method: "PUT", headers: {} },
        new File(["x"], "a.png"),
        () => undefined,
      ).promise,
    ).rejects.toEqual({
      status: 403,
      aborted: false,
      body: '{"error":"signature mismatch"}',
    });

    class AbortXhr {
      upload = { onprogress: null };
      status = 0;
      responseText = "";
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      onabort: (() => void) | null = null;
      open() {}
      setRequestHeader() {}
      send() {}
      abort() {
        this.onabort?.();
      }
    }
    vi.stubGlobal("XMLHttpRequest", AbortXhr);
    const upload = uploadWithProgress(
      { url: "/u", method: "PUT", headers: {} },
      new File(["x"], "a.png"),
      () => undefined,
    );
    upload.abort();
    await expect(upload.promise).rejects.toEqual({ status: 0, aborted: true });
  });

  it("rejects with timedOut when the XHR times out", async () => {
    class TimeoutXhr {
      upload = { onprogress: null };
      status = 0;
      responseText = "";
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      onabort: (() => void) | null = null;
      ontimeout: (() => void) | null = null;
      open() {}
      setRequestHeader() {}
      send() {
        this.ontimeout?.();
      }
      abort() {}
    }
    vi.stubGlobal("XMLHttpRequest", TimeoutXhr);
    await expect(
      uploadWithProgress(
        { url: "/u", method: "PUT", headers: {} },
        new File(["x"], "a.png"),
        () => undefined,
      ).promise,
    ).rejects.toEqual({ status: 0, aborted: false, timedOut: true });
  });
});
