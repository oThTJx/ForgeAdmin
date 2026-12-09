import {
  CloudServerOutlined,
  MailOutlined,
  MessageOutlined,
  PayCircleOutlined,
  SafetyCertificateOutlined,
} from "@ant-design/icons";
import { App, Button, Skeleton } from "antd";
import { useEffect, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router";
import { AdminState } from "@/components/AdminState";
import type { useAsyncResource } from "@/shell/use-async-resource";
import {
  isExclusiveDefaultKind,
  localize,
  providerState,
  type ProviderCard,
} from "./model";
import { ProviderWorkbench } from "./ProviderWorkbench";
import type { ProviderCatalogSummary } from "./useProviderCatalog";

type ProviderResource = ReturnType<typeof useAsyncResource<ProviderCard[]>>;

const KIND_META: Record<
  string,
  { titleKey: string; hintKey: string; icon: ReactNode }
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

export type ProviderConsoleProps = {
  kind: string;
  providers: ProviderCard[];
  resource: ProviderResource;
  summary: ProviderCatalogSummary;
  allowWrite: boolean;
  /** Hide the summary heading when the parent page already shows the same title. */
  showSummaryHeading?: boolean;
  onDirtyChange?: (dirty: boolean) => void;
};

export function ProviderConsole({
  kind,
  providers,
  resource,
  summary,
  allowWrite,
  showSummaryHeading = true,
  onDirtyChange,
}: ProviderConsoleProps) {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const { modal } = App.useApp();
  const [selectedKey, setSelectedKey] = useState<string>();
  const [dirtyProvider, setDirtyProvider] = useState(false);
  const kindMeta = KIND_META[kind] ?? DEFAULT_KIND_META;
  const exclusiveDefault = kind === "*" ? true : isExclusiveDefaultKind(kind);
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
        onDirtyChange?.(false);
        setSelectedKey(nextKey);
      },
    });
  };

  if (resource.initialLoading) {
    return (
      <div className="fa-integrations-skeleton" aria-label={t("states.loading")}>
        <Skeleton active paragraph={{ rows: 2 }} />
        <Skeleton active paragraph={{ rows: 8 }} />
      </div>
    );
  }

  if (resource.error && providers.length === 0) {
    return (
      <AdminState
        tone="error"
        title={t("states.loadFailedTitle")}
        description={resource.error}
        action={<Button onClick={() => void resource.reload()}>{t("common.retry")}</Button>}
      />
    );
  }

  if (providers.length === 0) {
    return (
      <AdminState
        title={t("states.noRecordsTitle")}
        description={t("integrations.noProviders")}
      />
    );
  }

  return (
    <div className="fa-integrations-surface">
      <section className="fa-integrations-summary" aria-label={t("integrations.summary")}>
        {showSummaryHeading ? (
          <div className="fa-integrations-summary-heading">
            <span className="fa-integrations-summary-icon">{kindMeta.icon}</span>
            <div>
              <strong>{t(kindMeta.titleKey)}</strong>
              <p>{t(kindMeta.hintKey)}</p>
            </div>
          </div>
        ) : null}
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
          <div className={summary.needsAttention > 0 ? "is-attention" : undefined}>
            <dt>{t("integrations.metric.attention")}</dt>
            <dd>{summary.needsAttention}</dd>
          </div>
        </dl>
      </section>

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
                    selectedProvider?.provider_key === provider.provider_key ? "true" : undefined
                  }
                  className={`fa-provider-option${
                    selectedProvider?.provider_key === provider.provider_key ? " is-selected" : ""
                  }`}
                  onClick={() => selectProvider(provider.provider_key)}
                >
                  <span className={`fa-config-state-dot fa-config-state-dot--${state.tone}`} />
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
            onDirtyChange={(dirty) => {
              setDirtyProvider(dirty);
              onDirtyChange?.(dirty);
            }}
            allowWrite={allowWrite}
          />
        ) : null}
      </div>

      <IntegrationRelatedOperations kind={kind} onNavigate={navigate} />
    </div>
  );
}

function IntegrationRelatedOperations({
  kind,
  onNavigate,
}: {
  kind: string;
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

export { KIND_META, DEFAULT_KIND_META };
