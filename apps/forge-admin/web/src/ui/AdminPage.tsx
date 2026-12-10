import type { ReactNode } from "react";

type AdminPageProps = {
  title?: ReactNode;
  subtitle?: ReactNode;
  extra?: ReactNode;
  children: ReactNode;
  className?: string;
  /**
   * Multi-tab shell already shows the page name on the tab strip.
   * Titles are suppressed by default so content does not repeat the chrome.
   */
  hideTitle?: boolean;
};

/** Shared page chrome for non-CRUD admin surfaces (MineAdmin / ProLayout style). */
export function AdminPage({
  title,
  subtitle,
  extra,
  children,
  className,
  hideTitle = true,
}: AdminPageProps) {
  const showTitle = title != null && !hideTitle;
  const showHeading = showTitle || subtitle != null;
  const showHeader = showHeading || extra != null;
  return (
    <div className={`fa-admin-page${className ? ` ${className}` : ""}`}>
      {showHeader ? (
        <header
          className={`fa-admin-page-header${showHeading ? "" : " fa-admin-page-header--actions-only"}`}
        >
          {showHeading ? (
            <div className="fa-admin-page-heading">
              {showTitle ? <h1 className="fa-admin-page-title">{title}</h1> : null}
              {subtitle != null ? <p className="fa-admin-page-subtitle">{subtitle}</p> : null}
            </div>
          ) : null}
          {extra != null ? <div className="fa-admin-page-extra">{extra}</div> : null}
        </header>
      ) : null}
      <div className="fa-admin-page-body">{children}</div>
    </div>
  );
}
