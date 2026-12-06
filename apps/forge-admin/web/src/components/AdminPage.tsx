import type { ReactNode } from "react";

type AdminPageProps = {
  title?: ReactNode;
  subtitle?: ReactNode;
  extra?: ReactNode;
  children: ReactNode;
  className?: string;
};

/** Shared page chrome for non-CRUD admin surfaces (MineAdmin / ProLayout style). */
export function AdminPage({ title, subtitle, extra, children, className }: AdminPageProps) {
  const showHeader = title != null || subtitle != null || extra != null;
  return (
    <div className={`fa-admin-page${className ? ` ${className}` : ""}`}>
      {showHeader ? (
        <header className="fa-admin-page-header">
          <div className="fa-admin-page-heading">
            {title != null ? <h1 className="fa-admin-page-title">{title}</h1> : null}
            {subtitle != null ? <p className="fa-admin-page-subtitle">{subtitle}</p> : null}
          </div>
          {extra != null ? <div className="fa-admin-page-extra">{extra}</div> : null}
        </header>
      ) : null}
      <div className="fa-admin-page-body">{children}</div>
    </div>
  );
}
