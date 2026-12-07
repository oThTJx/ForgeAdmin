import { DIALOG_WIDTHS, dictItemsResource, dictTypesResource } from "@/admin";
import { SettingOutlined } from "@ant-design/icons";
import { App, Button, Drawer, List, Typography } from "antd";
import { useCallback, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "../components/AdminPage";
import { AdminState } from "../components/AdminState";
import { PageSkeleton } from "../components/skeletons";
import { client } from "../forge-client";
import { useAsyncResource } from "../shell/use-async-resource";
import { CrudModalPage } from "./crud-page";

type DictTypeRow = {
  id: string;
  code: string;
  name: string;
};

export function DictsPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const [selectedCode, setSelectedCode] = useState<string | null>(null);
  const [manageOpen, setManageOpen] = useState(false);

  const resource = useAsyncResource(
    useCallback(
      () =>
        client
          .get<{ data: DictTypeRow[] }>("/admin/dict-types?_limit=200")
          .then((body) => body.data ?? []),
      [],
    ),
    [] as DictTypeRow[],
    {
      onError: (text) => message.error(text || t("common.loadFailed")),
      onSuccess: (next) =>
        setSelectedCode((previous) => {
          if (previous && next.some((row) => row.code === previous)) return previous;
          return next[0]?.code ?? null;
        }),
    },
  );
  const types = resource.data;

  const selected = useMemo(
    () => types.find((row) => row.code === selectedCode) ?? null,
    [types, selectedCode],
  );

  if (resource.initialLoading) return <PageSkeleton layout="table" />;

  return (
    <AdminPage
      title={t("dicts.title")}
      subtitle={t("dicts.hint")}
      extra={
        <Button icon={<SettingOutlined />} onClick={() => setManageOpen(true)}>
          {t("dicts.manageTypes")}
        </Button>
      }
    >
      <div className="fa-dict-layout">
        <aside className="fa-dict-sider fa-card">
          <div className="fa-dict-sider-head">
            <Typography.Text strong>{t("dicts.types")}</Typography.Text>
            <Button type="link" size="small" onClick={() => void resource.reload()} loading={resource.loading}>
              {t("common.refresh")}
            </Button>
          </div>
          <List
            size="small"
            loading={resource.loading}
            locale={{
              emptyText: resource.error ? (
                <AdminState
                  tone="error"
                  title={t("common.loadFailed")}
                  description={resource.error}
                  action={
                    <Button type="link" onClick={() => void resource.reload()}>
                      {t("common.retry")}
                    </Button>
                  }
                />
              ) : (
                <AdminState
                  title={t("states.noDictTypesTitle")}
                  description={t("states.noDictTypesBody")}
                />
              ),
            }}
            dataSource={types}
            renderItem={(row) => (
              <List.Item
                className={`fa-dict-type-item${row.code === selectedCode ? " is-active" : ""}`}
                onClick={() => setSelectedCode(row.code)}
                onKeyDown={(event) => {
                  if (event.key === "Enter" || event.key === " ") {
                    event.preventDefault();
                    setSelectedCode(row.code);
                  }
                }}
                role="button"
                tabIndex={0}
                aria-pressed={row.code === selectedCode}
              >
                <div className="fa-dict-type-main">
                  <span className="fa-dict-type-name">{row.name}</span>
                  <code className="fa-code">{row.code}</code>
                </div>
              </List.Item>
            )}
          />
        </aside>

        <section className="fa-dict-main">
          {selectedCode ? (
            <CrudModalPage
              key={selectedCode}
              resource={dictItemsResource}
              hideTitle
              description={
                selected
                  ? t("dicts.itemsFor", { name: selected.name, code: selected.code })
                  : t("dicts.items")
              }
              fixedFilters={{ type_code: selectedCode }}
              createDefaults={{ type_code: selectedCode }}
            />
          ) : (
            <div className="fa-card fa-dict-empty">
              <AdminState
                title={t("states.noDictSelectionTitle")}
                description={t("states.noDictSelectionBody")}
              />
            </div>
          )}
        </section>
      </div>

      <Drawer
        title={t("dicts.manageTypes")}
        width={DIALOG_WIDTHS.tableDrawer}
        open={manageOpen}
        onClose={() => {
          setManageOpen(false);
          void resource.reload();
        }}
        destroyOnHidden
      >
        <CrudModalPage
          resource={dictTypesResource}
          formWidth={DIALOG_WIDTHS.smallModal}
          description={t("dicts.typesHint")}
        />
      </Drawer>
    </AdminPage>
  );
}
