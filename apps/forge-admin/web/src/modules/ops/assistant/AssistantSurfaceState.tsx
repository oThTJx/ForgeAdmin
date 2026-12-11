import { Alert, Button, Skeleton, Typography } from "antd";

export type AssistantSurfaceKind =
  | "empty"
  | "loading"
  | "streaming"
  | "reconnecting"
  | "interrupted"
  | "failed"
  | "offline"
  | null;

export function composerDisabledForSurface(kind: AssistantSurfaceKind): boolean {
  return kind === "offline";
}

export type AssistantSurfaceStateProps = {
  kind: AssistantSurfaceKind;
  welcomeLabel: string;
  loadingLabel: string;
  failedLabel: string;
  retryLabel: string;
  offlineLabel: string;
  onRetry?: () => void;
};

export function AssistantSurfaceState({
  kind,
  welcomeLabel,
  loadingLabel,
  failedLabel,
  retryLabel,
  offlineLabel,
  onRetry,
}: AssistantSurfaceStateProps) {
  if (!kind || kind === "streaming") return null;

  if (kind === "empty") {
    return (
      <Typography.Paragraph
        type="secondary"
        data-testid="assistant-surface-empty"
        style={{ marginBottom: 0 }}
      >
        {welcomeLabel}
      </Typography.Paragraph>
    );
  }

  if (kind === "loading") {
    return (
      <div data-testid="assistant-surface-loading">
        <Typography.Text type="secondary">{loadingLabel}</Typography.Text>
        <Skeleton active paragraph={{ rows: 2 }} title={false} />
      </div>
    );
  }

  if (kind === "offline") {
    return (
      <div data-testid="assistant-surface-offline">
        <Alert type="warning" showIcon message={offlineLabel} />
      </div>
    );
  }

  if (kind === "failed") {
    return (
      <div data-testid="assistant-surface-failed" style={{ display: "grid", gap: 8 }}>
        <Alert type="error" showIcon message={failedLabel} />
        {onRetry ? (
          <Button data-testid="assistant-surface-retry" onClick={onRetry}>
            {retryLabel}
          </Button>
        ) : null}
      </div>
    );
  }

  if (kind === "reconnecting" || kind === "interrupted") {
    return (
      <div data-testid={`assistant-surface-${kind}`}>
        <Alert
          type={kind === "reconnecting" ? "info" : "warning"}
          showIcon
          message={kind === "reconnecting" ? loadingLabel : failedLabel}
        />
      </div>
    );
  }

  return null;
}
