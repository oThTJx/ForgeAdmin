import { ReloadOutlined } from "@ant-design/icons";
import { Button, Tabs } from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { hasPermission, useIdentity } from "@/admin";
import { AdminPage } from "@/components/AdminPage";
import { DEFAULT_KIND_META, KIND_META, ProviderConsole } from "./ProviderConsole";
import { PaymentEventsPanel } from "./PaymentEventsPanel";
import { useProviderCatalog } from "./useProviderCatalog";

type KindFilter = string | "*";

export function IntegrationsKindPage({ kind }: { kind: KindFilter }) {
  const { t } = useTranslation();
  const { data: identity } = useIdentity<{ permissions?: string[] }>();
  const allowWrite = hasPermission(identity?.permissions ?? [], "integrations", "update");
  const [paymentView, setPaymentView] = useState<"providers" | "callbacks">("providers");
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
      {kind === "payment" ? (
        <Tabs
          className="fa-integrations-subnav"
          activeKey={paymentView}
          onChange={(key) => setPaymentView(key as "providers" | "callbacks")}
          items={[
            {
              key: "providers",
              label: t("integrations.paymentView.providers"),
            },
            {
              key: "callbacks",
              label: t("integrations.paymentView.callbacks"),
            },
          ]}
        />
      ) : null}

      {kind === "payment" && paymentView === "callbacks" ? (
        <PaymentEventsPanel allowWrite={allowWrite} />
      ) : (
        <ProviderConsole
          kind={kind}
          providers={providers}
          resource={resource}
          summary={summary}
          allowWrite={allowWrite}
        />
      )}
    </AdminPage>
  );
}

export function MailConfigPage() {
  return <IntegrationsKindPage kind="email" />;
}

export function SmsConfigPage() {
  return <IntegrationsKindPage kind="sms" />;
}

export function StorageConfigPage() {
  return <IntegrationsKindPage kind="storage" />;
}

export function ChannelsConfigPage() {
  return <IntegrationsKindPage kind="channel" />;
}

export function PaymentConfigPage() {
  return <IntegrationsKindPage kind="payment" />;
}

/** Legacy route: redirect to the providers console. */
export function AiConfigPage() {
  if (typeof window !== "undefined") {
    window.location.replace("/system/infra/ai/providers");
  }
  return null;
}
