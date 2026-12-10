import { describe, expect, it } from "vitest";
import {
  acceptedExtensions,
  bytesToMiB,
  formatForFilename,
  formatsAllowedByPolicy,
  mibToBytes,
  validateCandidateFile,
} from "../../src/modules/infra/storage/model";
import type {
  EffectiveUploadPolicy,
  StorageFormat,
} from "../../src/modules/infra/storage/types";

const formats = [
  {
    id: "png",
    kind: "image",
    name: { "zh-CN": "PNG", "en-US": "PNG" },
    extensions: ["png"],
    content_type: "image/png",
    image: true,
  },
  {
    id: "jpeg",
    kind: "image",
    name: { "zh-CN": "JPEG", "en-US": "JPEG" },
    extensions: ["jpg", "jpeg"],
    content_type: "image/jpeg",
    image: true,
  },
] as StorageFormat[];

const policy: EffectiveUploadPolicy = {
  policy_key: "default",
  boundary_revision: 1,
  policy_revision: 1,
  max_file_bytes: 2 * 1024 * 1024,
  allowed_formats: ["png", "jpeg"],
  max_image_width: 8192,
  max_image_height: 8192,
  max_image_pixels: 32_000_000,
  quota_bytes_per_owner: 0,
  upload_intent_ttl_secs: 900,
};

function fakeFile(name: string, size: number): Pick<File, "name" | "size"> {
  return { name, size };
}

describe("storage policy model", () => {
  it("converts MiB without binary rounding drift", () => {
    expect(mibToBytes(2)).toBe(2 * 1024 * 1024);
    expect(bytesToMiB(2 * 1024 * 1024)).toBe(2);
  });

  it("builds accept values and canonical MIME from the server catalog", () => {
    expect(acceptedExtensions(formats)).toEqual([".png", ".jpg", ".jpeg"]);
    expect(formatForFilename(formats, "avatar.JPG")?.content_type).toBe("image/jpeg");
  });

  it("narrows accept extensions to the effective policy formats", () => {
    const pngOnly = formatsAllowedByPolicy(formats, ["png"]);
    expect(acceptedExtensions(pngOnly)).toEqual([".png"]);
    expect(validateCandidateFile(fakeFile("a.jpg", 10), { ...policy, allowed_formats: ["png"] }, formats))
      .toContain("format");
  });

  it("rejects oversized and unknown-extension files before intent creation", () => {
    expect(validateCandidateFile(fakeFile("a.svg", 10), policy, formats)).toContain("format");
    expect(
      validateCandidateFile(fakeFile("a.png", policy.max_file_bytes + 1), policy, formats),
    ).toContain("too large");
  });
});
