import { InboxOutlined } from "@ant-design/icons";
import { Empty, Tag, Typography } from "antd";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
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
  return <div className="fa-ai-toolbar">{children}</div>;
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
  metrics: Array<{ label: ReactNode; value: ReactNode; tone?: "attention" }>;
}) {
  return (
    <section
      className="fa-ai-workspace-summary"
      data-testid="ai-workspace-summary"
      aria-label={typeof title === "string" ? title : undefined}
    >
      <div className="fa-ai-workspace-heading">
        <span className="fa-ai-workspace-icon">{icon}</span>
        <div>
          <strong>{title}</strong>
          <p>{description}</p>
        </div>
      </div>
      <dl className="fa-ai-workspace-metrics">
        {metrics.map((metric, index) => (
          <div
            key={index}
            className={metric.tone === "attention" ? "is-attention" : undefined}
          >
            <dt>{metric.label}</dt>
            <dd>{metric.value}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}

export function AiDataSurface({ children }: { children: ReactNode }) {
  return <div className="fa-ai-data-surface">{children}</div>;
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
    <div className="fa-ai-entity">
      <div className="fa-ai-entity-title">{title}</div>
      {subtitle ? <div className="fa-ai-entity-subtitle">{subtitle}</div> : null}
      {meta ? <div className="fa-ai-entity-meta">{meta}</div> : null}
    </div>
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
    <section className={`fa-ai-section${className ? ` ${className}` : ""}`}>
      <header className="fa-ai-section-head">
        <div>
          <h3>{title}</h3>
          {description ? <p>{description}</p> : null}
        </div>
        {extra ? <div className="fa-ai-section-extra">{extra}</div> : null}
      </header>
      <div className="fa-ai-section-body">{children}</div>
    </section>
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
      <Empty
        image={<InboxOutlined className="fa-ai-empty-icon" />}
        styles={{ image: { height: 44 } }}
        description={
          <div className="fa-ai-empty-copy">
            <strong>{title}</strong>
            <span>{description}</span>
          </div>
        }
      >
        {action}
      </Empty>
    </div>
  );
}

export function AiFilterGrid({ children }: { children: ReactNode }) {
  return <div className="fa-ai-filter-grid">{children}</div>;
}
