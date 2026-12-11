import { Alert } from "antd";

export type StreamBannerKind =
  | "reconnecting"
  | "interrupted"
  | "failed"
  | "offline"
  | null;

export type StreamStatusBannerProps = {
  kind: StreamBannerKind;
  label: string;
};

export function StreamStatusBanner({ kind, label }: StreamStatusBannerProps) {
  if (!kind) return null;
  const type =
    kind === "reconnecting"
      ? "info"
      : kind === "interrupted"
        ? "warning"
        : "error";
  return (
    <div data-testid="assistant-stream-banner">
      <Alert type={type} showIcon message={label} />
    </div>
  );
}

export type StreamTransportStatus = "sse" | "reconnecting" | "polling" | "ok";

export function bannerKindFromTransport(
  status: StreamTransportStatus | null,
): StreamBannerKind {
  if (status === "reconnecting") return "reconnecting";
  return null;
}
