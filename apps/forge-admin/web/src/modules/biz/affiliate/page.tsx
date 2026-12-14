import { CrudModalPage } from "@/ui/crud/page";
import { affiliateSettlementResource } from "@/core/resources/affiliate";

export default function AffiliateSettlementList() {
  return <CrudModalPage resource={affiliateSettlementResource} />;
}
