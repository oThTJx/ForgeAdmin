import type { ReactNode } from "react";

export function AdminState({
  title,
  description,
  action,
  tone = "empty",
}: {
  title: ReactNode;
  description?: ReactNode;
  action?: ReactNode;
  tone?: "empty" | "error";
}) {
  return (
    <section
      className={`fa-inline-state fa-inline-state--${tone}`}
      role={tone === "error" ? "alert" : "status"}
    >
      <div className="fa-inline-state-copy">
        <strong>{title}</strong>
        {description ? <p>{description}</p> : null}
      </div>
      {action ? <div className="fa-inline-state-action">{action}</div> : null}
    </section>
  );
}
