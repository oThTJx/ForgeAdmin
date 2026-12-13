import { Card, Flex, Space, Statistic, Tag, Typography, theme } from "antd";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { AdminState } from "@/ui/AdminState";
import {
  operationLabelKey,
  statusPresentation,
  type AiStatusTone,
} from "./presentation";

const STATUS_COLOR: Record<AiStatusTone, string | undefined> = {
  success: "success",
  info: "processing",
  warning: "warning",
  danger: "error",
  neutral: undefined,
};

export function AiStatusTag({
  status,
  text,
  testId,
}: {
  status: string;
  text?: string;
  testId?: string;
}) {
  const { t } = useTranslation();
  const presentation = statusPresentation(status);
  return (
    <Tag
      color={STATUS_COLOR[presentation.tone]}
      className={`fa-ai-status fa-ai-status--${presentation.tone}`}
      data-testid={testId}
    >
      {text ?? t(presentation.labelKey)}
    </Tag>
  );
}

export function AiPageToolbar({ children }: { children: ReactNode }) {
  return (
    <Space wrap className="fa-ai-toolbar">
      {children}
    </Space>
  );
}

export function AiWorkspaceSummary({
  icon,
  title,
  description,
  metrics,
}: {
  icon: ReactNode;
  title: ReactNode;
  description: ReactNode;
  metrics: Array<{ label: ReactNode; value: string | number; tone?: "attention" }>;
}) {
  const { token } = theme.useToken();
  return (
    <Card data-testid="ai-workspace-summary">
      <Flex justify="space-between" align="center" gap="large" wrap>
        <Space align="start" size="middle">
          <Flex
            align="center"
            justify="center"
            style={{
              width: 32,
              height: 32,
              flex: "0 0 32px",
              borderRadius: token.borderRadius,
              background: token.colorPrimaryBg,
              color: token.colorPrimary,
              fontSize: token.fontSizeLG,
            }}
          >
            {icon}
          </Flex>
          <Space orientation="vertical" size={0}>
            <Typography.Text strong style={{ fontSize: token.fontSizeLG }}>
              {title}
            </Typography.Text>
            <Typography.Text type="secondary">{description}</Typography.Text>
          </Space>
        </Space>
        <Flex gap="large" wrap>
          {metrics.map((metric, index) => (
            <Statistic
              key={index}
              title={metric.label}
              value={metric.value}
              styles={
                metric.tone === "attention"
                  ? { content: { color: token.colorError } }
                  : undefined
              }
            />
          ))}
        </Flex>
      </Flex>
    </Card>
  );
}

export function AiDataSurface({ children }: { children: ReactNode }) {
  return <Card styles={{ body: { padding: 0 } }}>{children}</Card>;
}

export function AiOperationTag({ operation }: { operation: string }) {
  const { t } = useTranslation();
  return <Tag className="fa-ai-operation">{t(operationLabelKey(operation))}</Tag>;
}

export function AiCodeValue({
  children,
  title,
}: {
  children: ReactNode;
  title?: string;
}) {
  return (
    <Typography.Text code title={title} className="fa-ai-code-value">
      {children}
    </Typography.Text>
  );
}

export function AiEntityIdentity({
  title,
  subtitle,
  meta,
}: {
  title: ReactNode;
  subtitle?: ReactNode;
  meta?: ReactNode;
}) {
  return (
    <Space orientation="vertical" size={0}>
      <Typography.Text strong>{title}</Typography.Text>
      {subtitle ? <Typography.Text type="secondary">{subtitle}</Typography.Text> : null}
      {meta}
    </Space>
  );
}

export function AiSection({
  title,
  description,
  extra,
  children,
  className,
}: {
  title: ReactNode;
  description?: ReactNode;
  extra?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <Card
      className={className}
      title={
        <div>
          <Typography.Title level={5} style={{ margin: 0 }}>
            {title}
          </Typography.Title>
          {description ? (
            <Typography.Text type="secondary" style={{ fontWeight: "normal" }}>
              {description}
            </Typography.Text>
          ) : null}
        </div>
      }
      extra={extra}
    >
      {children}
    </Card>
  );
}

export function AiEmptyState({
  title,
  description,
  action,
}: {
  title: ReactNode;
  description: ReactNode;
  action?: ReactNode;
}) {
  return (
    <div className="fa-ai-empty">
      <AdminState title={title} description={description} action={action} />
    </div>
  );
}

export function AiFilterGrid({ children }: { children: ReactNode }) {
  return <div className="fa-ai-filter-grid">{children}</div>;
}
