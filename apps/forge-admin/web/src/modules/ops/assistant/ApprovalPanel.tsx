import { Alert, Button, Space, Spin, Typography } from "antd";

export type ApprovalUiStatus =
  | "pending"
  | "approved"
  | "denied"
  | "expired"
  | "stale";

export type ApprovalUiState = {
  status: ApprovalUiStatus;
  toolCallKey: string | null;
  summary: string;
  canApprove: boolean;
  busy: boolean;
};

export type ApprovalRequiredInput = {
  tool_call_key?: string | null;
  summary?: string | null;
  expires_at_unix?: number | null;
};

export type ApprovalDecidedInput = {
  tool_call_key?: string | null;
  approved?: boolean | null;
  reason?: string | null;
};

export function deriveApprovalUiState(input: {
  required?: ApprovalRequiredInput | null;
  decided?: ApprovalDecidedInput | null;
  nowUnix?: number;
  busy?: boolean;
}): ApprovalUiState {
  const now = input.nowUnix ?? Math.floor(Date.now() / 1000);
  const required = input.required ?? null;
  const decided = input.decided ?? null;
  const key =
    typeof required?.tool_call_key === "string" && required.tool_call_key.trim()
      ? required.tool_call_key.trim()
      : null;
  const summary =
    (typeof required?.summary === "string" && required.summary.trim()) ||
    key ||
    "";

  if (!key) {
    return {
      status: "stale",
      toolCallKey: null,
      summary,
      canApprove: false,
      busy: false,
    };
  }

  if (
    decided &&
    (decided.tool_call_key == null ||
      decided.tool_call_key === key ||
      decided.tool_call_key === "")
  ) {
    const approved = decided.approved === true;
    return {
      status: approved ? "approved" : "denied",
      toolCallKey: key,
      summary,
      canApprove: false,
      busy: false,
    };
  }

  const expires = Number(required?.expires_at_unix);
  if (Number.isFinite(expires) && expires > 0 && now >= expires) {
    return {
      status: "expired",
      toolCallKey: key,
      summary,
      canApprove: false,
      busy: false,
    };
  }

  return {
    status: "pending",
    toolCallKey: key,
    summary,
    canApprove: true,
    busy: Boolean(input.busy),
  };
}

export type ApprovalPanelProps = {
  state: ApprovalUiState;
  approveLabel: string;
  denyLabel: string;
  errorLabel: string;
  pendingLabel: string;
  approvedLabel: string;
  deniedLabel: string;
  expiredLabel: string;
  staleLabel: string;
  onApprove: () => void;
  onDeny: () => void;
};

function statusLabel(
  status: ApprovalUiStatus,
  labels: Pick<
    ApprovalPanelProps,
    | "pendingLabel"
    | "approvedLabel"
    | "deniedLabel"
    | "expiredLabel"
    | "staleLabel"
  >,
): string {
  switch (status) {
    case "approved":
      return labels.approvedLabel;
    case "denied":
      return labels.deniedLabel;
    case "expired":
      return labels.expiredLabel;
    case "stale":
      return labels.staleLabel;
    default:
      return labels.pendingLabel;
  }
}

export function ApprovalPanel({
  state,
  approveLabel,
  denyLabel,
  errorLabel,
  pendingLabel,
  approvedLabel,
  deniedLabel,
  expiredLabel,
  staleLabel,
  onApprove,
  onDeny,
}: ApprovalPanelProps) {
  const showError = state.status === "stale";
  const showActions = state.status === "pending" || state.status === "stale";
  return (
    <div data-testid="assistant-approval-panel" style={{ display: "grid", gap: 8 }}>
      <Typography.Text data-testid="assistant-approval-status">
        {statusLabel(state.status, {
          pendingLabel,
          approvedLabel,
          deniedLabel,
          expiredLabel,
          staleLabel,
        })}
        {state.summary ? ` · ${state.summary}` : ""}
      </Typography.Text>
      {showError ? (
        <div data-testid="assistant-approval-error">
          <Alert type="error" showIcon message={errorLabel} />
        </div>
      ) : null}
      {state.busy ? (
        <span data-testid="assistant-approval-spinner">
          <Spin size="small" />
        </span>
      ) : null}
      {showActions ? (
        <Space>
          <Button
            type="primary"
            data-testid="assistant-approval-approve"
            disabled={!state.canApprove || state.busy}
            onClick={onApprove}
          >
            {approveLabel}
          </Button>
          <Button
            data-testid="assistant-approval-deny"
            disabled={!state.canApprove || state.busy || !state.toolCallKey}
            onClick={onDeny}
          >
            {denyLabel}
          </Button>
        </Space>
      ) : null}
    </div>
  );
}
