import { afterEach, describe, expect, it, vi } from "vitest";
import { resolveUploadTarget } from "../../src/modules/infra/integrations/model";
import {
  describeUploadFailure,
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

  it("reports progress and resolves on 2xx", async () => {
    class FakeXhr {
      upload = {
        onprogress: null as
          | ((event: { lengthComputable: boolean; loaded: number; total: number }) => void)
          | null,
      };
      status = 0;
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      open() {}
      setRequestHeader() {}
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
      { url: "/u", method: "PUT", headers: {} },
      new File(["x"], "a.png"),
      (ratio) => ratios.push(ratio),
    ).promise;
    expect(ratios).toContain(0.5);
  });
});
