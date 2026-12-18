import { Alert } from "antd";
import { useIdentity } from "@/core/auth/identity";

/** Persistent banner while a support impersonation session is active. */
export function ImpersonationBanner() {
  const { data: identity } = useIdentity();
  const grant = identity?.impersonation;
  if (!identity?.impersonating || !grant) return null;
  const expires = new Date(grant.expires_at_unix * 1000).toLocaleString();
  return (
    <Alert
      banner
      showIcon
      type="warning"
      message={`正在以租户身份操作 · 工单 ${grant.ticket}`}
      description={`${grant.reason} · ${grant.read_only ? "只读" : "可写"} · 到期 ${expires}`}
    />
  );
}
