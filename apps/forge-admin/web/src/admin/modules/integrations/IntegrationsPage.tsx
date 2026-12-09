import {
  CloudServerOutlined,
  MailOutlined,
  MessageOutlined,
  PayCircleOutlined,
  ReloadOutlined,
  SafetyCertificateOutlined,
} from "@ant-design/icons";
import { App, Button, Skeleton, Tabs } from "antd";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router";
import { hasPermission, useIdentity } from "@/admin";
import { AdminPage } from "@/components/AdminPage";
import { AdminState } from "@/components/AdminState";
import { adminQueryKeys } from "@/admin/query/keys";
import { adminApi } from "@/forge-client";
import { useAsyncResource } from "@/shell/use-async-resource";
import {
  isExclusiveDefaultKind,
  localize,
  orderProviders,
  providerState,
  type ProviderCard,
} from "./model";
import { PaymentEventsPanel } from "./PaymentEventsPanel";
import { ProviderWorkbench } from "./ProviderWorkbench";

type KindFilter = string | "*";

const KIND_META: Record<
  string,
  { titleKey: string; hintKey: string; icon: React.ReactNode }
> = {
  email: {
    titleKey: "integrations.page.email.title",
    hintKey: "integrations.page.email.hint",
    icon: <MailOutlined />,
  },
  sms: {
    titleKey: "integrations.page.sms.title",
    hintKey: "integrations.page.sms.hint",
    icon: <MessageOutlined />,
  },
  storage: {
    titleKey: "integrations.page.storage.title",
    hintKey: "integrations.page.storage.hint",
    icon: <CloudServerOutlined />,
  },
  channel: {
    titleKey: "integrations.page.channel.title",
    hintKey: "integrations.page.channel.hint",
    icon: <SafetyCertificateOutlined />,
  },
  payment: {
    titleKey: "integrations.page.payment.title",
    hintKey: "integrations.page.payment.hint",
    icon: <PayCircleOutlined />,
  },
};

const DEFAULT_KIND_META = {
  titleKey: "integrations.title",
  hintKey: "integrations.hint",
  icon: <SafetyCertificateOutlined />,
};

export function IntegrationsKindPage({ kind }: { kind: KindFilter }) {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const { modal } = App.useApp();
  const { data: identity } = useIdentity<{ permissions?: string[] }>();
  const allowWrite = hasPermission(identity?.permissions ?? [], "integrations", "update");
  const [selectedKey, setSelectedKey] = useState<string>();
  const [dirtyProvider, setDirtyProvider] = useState(false);
  const [paymentView, setPaymentView] = useState<"providers" | "callbacks">("providers");
  const kindMeta = KIND_META[kind] ?? DEFAULT_KIND_META;
  const exclusiveDefault = kind === "*" ? true : isExclusiveDefaultKind(kind);
  const resource = useAsyncResource(
    adminQueryKeys.integrations.providers(kind),
    useCallback(async () => {
      const response = await adminApi.integrations.list(kind === "*" ? undefined : kind);
      return (response.providers ?? []) as ProviderCard[];
    }, [kind]),
    [] as ProviderCard[],
  );
  const providers = useMemo(
    () => orderProviders(kind, resource.data),
    [kind, resource.data],
  );
  const selectedProvider =
    providers.find((provider) => provider.provider_key === selectedKey) ?? providers[0];

  useEffect(() => {
    if (!providers.length) {
      setSelectedKey(undefined);
      return;
    }
    if (!providers.some((provider) => provider.provider_key === selectedKey)) {
      setSelectedKey(providers[0].provider_key);
    }
  }, [providers, selectedKey]);

  const summary = useMemo(() => {
    let configured = 0;
    let active = 0;
    let needsAttention = 0;
    for (const provider of providers) {
      if (provider.connection) configured += 1;
      if (provider.connection?.enabled) active += 1;
      if (["attention", "error", "pending"].includes(providerState(provider).key)) {
        needsAttention += 1;
      }
    }
    return { configured, active, needsAttention };
  }, [providers]);

  const selectProvider = (nextKey: string) => {
    if (nextKey === selectedProvider?.provider_key) return;
    if (!dirtyProvider) {
      setSelectedKey(nextKey);
      return;
    }
    modal.confirm({
      title: t("integrations.unsavedTitle"),
      content: t("integrations.unsavedBody"),
      okText: t("integrations.leaveWithoutSaving"),
      cancelText: t("integrations.stayOnProvider"),
      onOk: () => {
        setDirtyProvider(false);
        setSelectedKey(nextKey);
      },
    });
  };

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
      {resource.initialLoading ? (
        <div className="fa-integrations-skeleton" aria-label={t("states.loading")}>
          <Skeleton active paragraph={{ rows: 2 }} />
          <Skeleton active paragraph={{ rows: 8 }} />
        </div>
      ) : resource.error && providers.length === 0 ? (
        <AdminState
          tone="error"
          title={t("states.loadFailedTitle")}
          description={resource.error}
          action={<Button onClick={() => void resource.reload()}>{t("common.retry")}</Button>}
        />
      ) : providers.length === 0 ? (
        <AdminState
          title={t("states.noRecordsTitle")}
          description={t("integrations.noProviders")}
        />
      ) : (
        <div className="fa-integrations-surface">
          <section className="fa-integrations-summary" aria-label={t("integrations.summary")}>
            <div className="fa-integrations-summary-heading">
              <span className="fa-integrations-summary-icon">{kindMeta.icon}</span>
              <div>
                <strong>{t(kindMeta.titleKey)}</strong>
                <p>{t(kindMeta.hintKey)}</p>
              </div>
            </div>
            <dl className="fa-integrations-metrics">
              <div>
                <dt>{t("integrations.metric.providers")}</dt>
                <dd>{providers.length}</dd>
              </div>
              <div>
                <dt>{t("integrations.metric.configured")}</dt>
                <dd>{summary.configured}</dd>
              </div>
              <div>
                <dt>
                  {t(
                    exclusiveDefault
                      ? "integrations.metric.default"
                      : "integrations.metric.enabled",
                  )}
                </dt>
                <dd>{summary.active}</dd>
              </div>
              <div
                className={
                  summary.needsAttention > 0 ? "is-attention" : undefined
                }
              >
                <dt>{t("integrations.metric.attention")}</dt>
                <dd>{summary.needsAttention}</dd>
              </div>
            </dl>
          </section>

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
            <>
              <div className="fa-integrations-workbench">
                <nav className="fa-provider-switcher" aria-label={t("integrations.providerList")}>
                  <div className="fa-provider-switcher-heading">
                    <span>{t("integrations.providers")}</span>
                    <span>{providers.length}</span>
                  </div>
                  <div>
                    {providers.map((provider) => {
                      const state = providerState(provider);
                      const title = localize(provider.title, i18n.language, provider.provider_key);
                      return (
                        <button
                          key={provider.provider_key}
                          type="button"
                          aria-current={
                            selectedProvider?.provider_key === provider.provider_key
                              ? "true"
                              : undefined
                          }
                          className={`fa-provider-option${
                            selectedProvider?.provider_key === provider.provider_key
                              ? " is-selected"
                              : ""
                          }`}
                          onClick={() => selectProvider(provider.provider_key)}
                        >
                          <span
                            className={`fa-config-state-dot fa-config-state-dot--${state.tone}`}
                          />
                          <span className="fa-provider-option-copy">
                            <strong>{title}</strong>
                            <small>{t(state.labelKey)}</small>
                          </span>
                          {provider.connection?.enabled ? (
                            <span className="fa-provider-default-mark">
                              {t(
                                exclusiveDefault
                                  ? "integrations.defaultShort"
                                  : "integrations.enabledShort",
                              )}
                            </span>
                          ) : null}
                        </button>
                      );
                    })}
                  </div>
                  <p className="fa-provider-switcher-note">
                    {t(
                      exclusiveDefault
                        ? "integrations.singleActiveHint"
                        : "integrations.concurrentActiveHint",
                    )}
                  </p>
                </nav>

                {selectedProvider ? (
                  <ProviderWorkbench
                    provider={selectedProvider}
                    onSaved={() => resource.reload({ silent: true })}
                    onDirtyChange={setDirtyProvider}
                    allowWrite={allowWrite}
                  />
                ) : null}
              </div>

              <IntegrationRelatedOperations kind={kind} onNavigate={navigate} />
            </>
          )}
        </div>
      )}
    </AdminPage>
  );
}

function IntegrationRelatedOperations({
  kind,
  onNavigate,
}: {
  kind: KindFilter;
  onNavigate: (path: string) => void;
}) {
  const { t } = useTranslation();
  const links =
    kind === "email" || kind === "sms"
      ? [
          {
            path: "/ops/messaging/deliveries",
            label: t("integrations.related.deliveryLog"),
            hint: t("integrations.related.deliveryLogHint"),
          },
        ]
      : kind === "storage"
        ? [
            {
              path: "/ops/files",
              label: t("integrations.related.fileLibrary"),
              hint: t("integrations.related.fileLibraryHint"),
            },
          ]
        : [];
  if (!links.length) return null;
  return (
    <section className="fa-integration-related" aria-label={t("integrations.related.title")}>
      <strong>{t("integrations.related.title")}</strong>
      <div>
        {links.map((link) => (
          <button
            key={link.path}
            type="button"
            className="fa-integration-related-link"
            onClick={() => onNavigate(link.path)}
          >
            <span>
              <b>{link.label}</b>
              <small>{link.hint}</small>
            </span>
            <span aria-hidden="true">›</span>
          </button>
        ))}
      </div>
    </section>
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
