import { ReloadOutlined } from "@ant-design/icons";
import { Button } from "antd";
import { useTranslation } from "react-i18next";
import { useIdentity } from "@/core/auth/identity";
import { hasPermission } from "@/core/resources/resource-registry";
import { AdminPage } from "@/ui/AdminPage";
import { DEFAULT_KIND_META, KIND_META, ProviderConsole } from "./ProviderConsole";
import { useProviderCatalog } from "./useProviderCatalog";

type KindFilter = string | "*";

export function IntegrationsKindPage({ kind }: { kind: KindFilter }) {
  const { t } = useTranslation();
  const { data: identity } = useIdentity<{ permissions?: string[] }>();
  const allowWrite = hasPermission(identity?.permissions ?? [], "integrations", "update");
  const kindMeta = KIND_META[kind] ?? DEFAULT_KIND_META;
  const { providers, resource, summary } = useProviderCatalog(kind);

  return (
    <AdminPage
      title={t(kindMeta.titleKey)}
      extra={
        <Button
          icon={<ReloadOutlined />}
          loading={resource.loading}
          onClick={() => void resource.reload()}
        >
          {t("common.refresh")}
        </Button>
      }
    >
      <ProviderConsole
        kind={kind}
        providers={providers}
        resource={resource}
        summary={summary}
        allowWrite={allowWrite}
      />
    </AdminPage>
  );
}

export function MailConfigPage() {
  return <IntegrationsKindPage kind="email" />;
}

export function SmsConfigPage() {
  return <IntegrationsKindPage kind="sms" />;
}

export function ChannelsConfigPage() {
  return <IntegrationsKindPage kind="channel" />;
}
