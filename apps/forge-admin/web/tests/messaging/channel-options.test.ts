import { describe, expect, it } from "vitest";
import {
  channelOptions,
  type ChannelCapabilitiesView,
} from "../../src/modules/ops/messaging/channel-options";

function cap(
  configured: boolean,
  reason?: string,
  flags: { transactional?: boolean; marketing?: boolean } = {},
) {
  return {
    configured,
    reason: reason ?? null,
    supports_transactional: flags.transactional ?? configured,
    supports_marketing: flags.marketing ?? false,
  };
}

describe("channelOptions", () => {
  it("unconfigured email is disabled with reason", () => {
    const caps: ChannelCapabilitiesView = {
      in_app: cap(true, undefined, { transactional: true, marketing: true }),
      email: cap(false, "SMTP is not configured"),
      sms: cap(false),
    };
    const o = channelOptions(caps, "transactional");
    expect(o.find((x) => x.value === "email")).toMatchObject({
      disabled: true,
      reason: "SMTP is not configured",
    });
  });

  it("marketing-only sms hides transactional sms", () => {
    const caps: ChannelCapabilitiesView = {
      in_app: cap(true, undefined, { transactional: true, marketing: true }),
      email: cap(true, undefined, { transactional: true, marketing: true }),
      sms: cap(true, undefined, { transactional: false, marketing: true }),
    };
    const transactional = channelOptions(caps, "transactional");
    expect(transactional.find((x) => x.value === "sms")).toBeUndefined();
    const marketing = channelOptions(caps, "marketing");
    expect(marketing.find((x) => x.value === "sms")).toMatchObject({
      disabled: false,
    });
  });
});
