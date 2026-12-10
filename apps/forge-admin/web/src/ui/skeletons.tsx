import type { CSSProperties, ReactNode } from "react";
import { useTranslation } from "react-i18next";

import type { PageArchetype } from "@/core/page-meta";

export type { PageArchetype };

export function SkLine({
  width = "100%",
  height = 12,
  className,
}: {
  width?: number | string;
  height?: number;
  className?: string;
}) {
  return (
    <span
      className={`fa-sk-line${className ? ` ${className}` : ""}`}
      style={{ width, height }}
      aria-hidden
    />
  );
}

export function SkBlock({
  width = "100%",
  height = 16,
  className,
}: {
  width?: number | string;
  height?: number;
  className?: string;
}) {
  return (
    <span
      className={`fa-sk-block${className ? ` ${className}` : ""}`}
      style={{ width, height }}
      aria-hidden
    />
  );
}

export function SkCircle({ size = 32 }: { size?: number }) {
  return <span className="fa-sk-circle" style={{ width: size, height: size }} aria-hidden />;
}

/** Table body placeholder for data-region first loads. */
export function TableSkeleton({
  rows = 8,
  columns = 5,
  className,
}: {
  rows?: number;
  columns?: number;
  className?: string;
}) {
  const cells = Array.from({ length: columns }, (_, index) => index);
  const grid = { "--fa-sk-cols": columns } as CSSProperties;
  return (
    <div className={`fa-sk-table${className ? ` ${className}` : ""}`} aria-hidden>
      <div className="fa-sk-table-head" style={grid}>
        {cells.map((cell) => (
          <SkBlock key={cell} height={10} width={cell === 0 ? 40 : "70%"} />
        ))}
      </div>
      {Array.from({ length: rows }, (_, row) => (
        <div className="fa-sk-table-row" style={grid} key={row}>
          {cells.map((cell) => (
            <SkBlock
              key={cell}
              height={12}
              width={cell === 0 ? "60%" : `${55 + ((row + cell) % 3) * 15}%`}
            />
          ))}
        </div>
      ))}
    </div>
  );
}

export function TableToolbarSkeleton() {
  return (
    <div className="fa-page-skeleton-toolbar" aria-hidden>
      <SkBlock width={240} height={32} />
      <SkBlock width={76} height={32} />
      <SkBlock width={76} height={32} />
    </div>
  );
}

export function MetricCardsSkeleton({ count = 4 }: { count?: number }) {
  return (
    <div className="fa-sk-metrics" aria-hidden>
      {Array.from({ length: count }, (_, index) => (
        <div className="fa-sk-metric" key={index}>
          <SkCircle size={34} />
          <div className="fa-sk-stack">
            <SkLine width="55%" height={10} />
            <SkBlock width="40%" height={22} />
          </div>
        </div>
      ))}
    </div>
  );
}

export function ChartSkeleton({ height = 220 }: { height?: number }) {
  return <span className="fa-sk-chart" style={{ height }} aria-hidden />;
}

export function ListSkeleton({ rows = 6 }: { rows?: number }) {
  return (
    <div className="fa-sk-list" aria-hidden>
      {Array.from({ length: rows }, (_, index) => (
        <div className="fa-sk-list-row" key={index}>
          <SkCircle size={28} />
          <div className="fa-sk-stack" style={{ flex: 1 }}>
            <SkLine width={`${45 + (index % 3) * 10}%`} height={11} />
            <SkLine width="30%" height={9} />
          </div>
        </div>
      ))}
    </div>
  );
}

export function FormRowsSkeleton({ fields = 4 }: { fields?: number }) {
  return (
    <div className="fa-sk-form" aria-hidden>
      {Array.from({ length: fields }, (_, index) => (
        <div className="fa-sk-form-row" key={index}>
          <SkLine width="70%" height={10} />
          <SkBlock height={30} />
        </div>
      ))}
    </div>
  );
}

function TableLayout() {
  return (
    <>
      <TableToolbarSkeleton />
      <div className="fa-page-skeleton-card">
        <TableSkeleton rows={9} />
      </div>
    </>
  );
}

function DashboardLayout() {
  return (
    <>
      <MetricCardsSkeleton />
      <div className="fa-sk-dashboard-grid">
        <div className="fa-page-skeleton-card">
          <SkLine width={140} height={14} />
          <div style={{ marginTop: 16 }}>
            <ChartSkeleton />
          </div>
        </div>
        <div className="fa-page-skeleton-card">
          <SkLine width={110} height={14} />
          <div style={{ marginTop: 16 }}>
            <ListSkeleton rows={5} />
          </div>
        </div>
      </div>
    </>
  );
}

function SettingsLayout() {
  return (
    <>
      <div className="fa-page-skeleton-card">
        <SkLine width={160} height={14} />
        <div style={{ marginTop: 16 }}>
          <FormRowsSkeleton fields={4} />
        </div>
      </div>
      <div className="fa-page-skeleton-card">
        <SkLine width={120} height={14} />
        <div style={{ marginTop: 16 }}>
          <FormRowsSkeleton fields={3} />
        </div>
      </div>
    </>
  );
}

function ChatLayout() {
  return (
    <div className="fa-sk-chat">
      <div className="fa-page-skeleton-card">
        <ListSkeleton rows={7} />
      </div>
      <div className="fa-page-skeleton-card fa-sk-chat-body">
        <div className="fa-sk-stack" style={{ gap: 18 }}>
          <SkBlock width="55%" height={48} />
          <SkBlock width="42%" height={64} />
          <SkBlock width="60%" height={40} />
        </div>
        <SkBlock height={44} />
      </div>
    </div>
  );
}

function FormLayout() {
  return (
    <div className="fa-page-skeleton-card">
      <SkLine width={150} height={14} />
      <div style={{ marginTop: 18 }}>
        <FormRowsSkeleton fields={6} />
      </div>
    </div>
  );
}

const LAYOUT_BODIES: Record<PageArchetype, () => ReactNode> = {
  table: TableLayout,
  dashboard: DashboardLayout,
  settings: SettingsLayout,
  chat: ChatLayout,
  form: FormLayout,
};

/**
 * Route-chunk placeholder shaped like the destination page. Keeps the tab
 * chrome and content geometry instead of replacing the pane with a spinner.
 */
export function PageSkeleton({ layout = "table" }: { layout?: PageArchetype }) {
  const { t } = useTranslation();
  const Body = LAYOUT_BODIES[layout] ?? TableLayout;
  return (
    <div
      className="fa-page-skeleton"
      role="status"
      aria-busy="true"
      aria-label={t("common.loadPage")}
    >
      <div className="fa-page-skeleton-head">
        <SkBlock width={180} height={22} />
        <SkLine width={300} height={11} />
      </div>
      <Body />
    </div>
  );
}
