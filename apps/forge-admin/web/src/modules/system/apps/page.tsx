import { ReloadOutlined } from "@ant-design/icons";
import { resolveI18n } from "@/core/platform/i18n";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { client } from "@/runtime/forge-client";
import { useQueryErrorNotice } from "@/runtime/use-query-error-notice";
import { AdminPage } from "@/ui/AdminPage";
import { MenuIcon } from "@/ui/icon";
import { useQuery } from "@tanstack/react-query";
import { App, Button, Empty, Skeleton, Tag, Typography } from "antd";
import { useTranslation } from "react-i18next";

type CatalogApp = {
  app_key: string;
  title: string;
  title_i18n?: Record<string, string> | null;
  icon?: string | null;
  home_path: string;
  platform: boolean;
  enabled: boolean;
  compiled: boolean;
};

type CatalogPluginHost = {
  id: string;
  title: string;
  enabled: boolean;
};

type CatalogPlugin = {
  id: string;
  title: string;
  title_i18n?: Record<string, string> | null;
  hosts: CatalogPluginHost[];
  enabled: boolean;
  compiled: boolean;
  all_hosts_enabled: boolean;
};

type AppCatalogView = {
  apps: CatalogApp[];
  plugins: CatalogPlugin[];
};

type AppCatalogResponse = { data: AppCatalogView };

async function fetchCatalog(): Promise<AppCatalogView> {
  const response = await client.get<AppCatalogResponse>("/admin/app-catalog");
  return {
    apps: response.data?.apps ?? [],
    plugins: response.data?.plugins ?? [],
  };
}

export default function AppCatalogPage() {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const locale = i18n.language as "zh-CN" | "en-US";
  const catalogQuery = useQuery({
    queryKey: adminQueryKeys.appCatalog.view(),
    queryFn: fetchCatalog,
    ...queryPolicy.page,
  });
  useQueryErrorNotice(catalogQuery.error, message.error);

  const catalog = catalogQuery.data;
  const apps = catalog?.apps ?? [];
  const plugins = catalog?.plugins ?? [];

  return (
    <AdminPage
      title={t("system.apps.title")}
      subtitle={t("system.apps.hint")}
      extra={
        <Button
          icon={<ReloadOutlined />}
          loading={catalogQuery.isFetching}
          onClick={() => void catalogQuery.refetch()}
        >
          {t("common.refresh")}
        </Button>
      }
    >
      <div className="fa-appcatalog">
        <p className="fa-appcatalog-note">{t("system.apps.readOnly")}</p>
        {catalogQuery.isLoading ? (
          <Skeleton active paragraph={{ rows: 6 }} />
        ) : (
          <div className="fa-appcatalog-columns">
            <section className="fa-appcatalog-column" data-testid="app-catalog-apps">
              <header className="fa-appcatalog-column-head">
                <h3>{t("system.apps.appsColumn")}</h3>
                <span>{apps.length}</span>
              </header>
              {apps.length === 0 ? (
                <Empty description={t("system.apps.emptyApps")} />
              ) : (
                <ul className="fa-appcatalog-list">
                  {apps.map((app) => {
                    const title = resolveI18n(app.title_i18n, app.title, locale);
                    const status = !app.compiled
                      ? { color: "default", label: t("system.apps.notCompiled") }
                      : app.enabled
                        ? { color: "green", label: t("system.apps.enabled") }
                        : { color: "orange", label: t("system.apps.disabled") };
                    return (
                      <li key={app.app_key} className="fa-appcatalog-card">
                        <div className="fa-appcatalog-card-head">
                          <span className="fa-appcatalog-card-icon">
                            <MenuIcon icon={app.icon} />
                          </span>
                          <span className="fa-appcatalog-card-title">
                            <strong>{title}</strong>
                            <code>{app.app_key}</code>
                          </span>
                          <span className="fa-appcatalog-card-tags">
                            {app.platform ? (
                              <Tag>{t("system.apps.platform")}</Tag>
                            ) : null}
                            <Tag color={status.color}>{status.label}</Tag>
                          </span>
                        </div>
                        <div className="fa-appcatalog-card-meta">
                          <Typography.Text type="secondary">
                            {t("system.apps.home")}
                          </Typography.Text>
                          <code>{app.home_path}</code>
                        </div>
                      </li>
                    );
                  })}
                </ul>
              )}
            </section>

            <section className="fa-appcatalog-column" data-testid="app-catalog-plugins">
              <header className="fa-appcatalog-column-head">
                <h3>{t("system.apps.pluginsColumn")}</h3>
                <span>{plugins.length}</span>
              </header>
              {plugins.length === 0 ? (
                <Empty description={t("system.apps.emptyPlugins")} />
              ) : (
                <ul className="fa-appcatalog-list">
                  {plugins.map((plugin) => {
                    const title = resolveI18n(plugin.title_i18n, plugin.title, locale);
                    const hostTitles = plugin.hosts
                      .map((host) => host.title)
                      .join(" / ");
                    const status = !plugin.compiled
                      ? { color: "default", label: t("system.apps.notCompiled") }
                      : plugin.enabled
                        ? { color: "green", label: t("system.apps.enabled") }
                        : { color: "orange", label: t("system.apps.disabled") };
                    return (
                      <li key={plugin.id} className="fa-appcatalog-card">
                        <div className="fa-appcatalog-card-head">
                          <span className="fa-appcatalog-card-title">
                            <strong>{title}</strong>
                            <code>{plugin.id}</code>
                          </span>
                          <span className="fa-appcatalog-card-tags">
                            {plugin.all_hosts_enabled ? null : (
                              <Tag color="red">{t("system.apps.hostDisabled")}</Tag>
                            )}
                            <Tag color={status.color}>{status.label}</Tag>
                          </span>
                        </div>
                        <div className="fa-appcatalog-card-meta">
                          <Typography.Text type="secondary">
                            {t("system.apps.requires", { hosts: hostTitles })}
                          </Typography.Text>
                          <code>{plugin.hosts.map((host) => host.id).join(" + ")}</code>
                        </div>
                      </li>
                    );
                  })}
                </ul>
              )}
            </section>
          </div>
        )}
      </div>
    </AdminPage>
  );
}
