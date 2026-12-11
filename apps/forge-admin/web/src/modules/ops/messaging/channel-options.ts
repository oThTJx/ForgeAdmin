/** Truthful channel pickers driven by `/admin/messaging/channels` capabilities. */

export type ChannelCapabilityView = {
  configured: boolean;
  driver?: string;
  reason?: string | null;
  supports_transactional?: boolean;
  supports_marketing?: boolean;
};

export type ChannelCapabilitiesView = {
  in_app: ChannelCapabilityView;
  email: ChannelCapabilityView;
  sms: ChannelCapabilityView;
};

export type MessageIntentView = "transactional" | "marketing";

export type ChannelOption = {
  value: "in_app" | "email" | "sms";
  labelKey: string;
  disabled: boolean;
  reason?: string | null;
};

function supportsIntent(cap: ChannelCapabilityView, intent: MessageIntentView): boolean {
  if (intent === "marketing") return Boolean(cap.supports_marketing);
  return Boolean(cap.supports_transactional);
}

/**
 * Build Select options for campaign channels.
 * Unconfigured channels stay visible but disabled (with reason).
 * Configured channels that do not support the intent are hidden.
 */
export function channelOptions(
  caps: ChannelCapabilitiesView,
  intent: MessageIntentView,
): ChannelOption[] {
  const values = ["in_app", "email", "sms"] as const;
  const options: ChannelOption[] = [];
  for (const value of values) {
    const cap = caps[value];
    if (!cap?.configured) {
      options.push({
        value,
        labelKey: `messaging.channelValues.${value}`,
        disabled: true,
        reason: cap?.reason ?? null,
      });
      continue;
    }
    if (!supportsIntent(cap, intent)) {
      continue;
    }
    options.push({
      value,
      labelKey: `messaging.channelValues.${value}`,
      disabled: false,
      reason: null,
    });
  }
  return options;
}
