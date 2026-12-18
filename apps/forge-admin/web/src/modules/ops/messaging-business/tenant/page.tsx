import { useIdentity } from "@/core/auth/identity";
import { BusinessMessagingPage } from "../BusinessMessagingPage";

export default function MessagingBusinessTenantPage() {
  const { data: identity } = useIdentity();
  return (
    <BusinessMessagingPage
      scope={identity?.scope === "product" ? "tenant_product" : "tenant"}
    />
  );
}
