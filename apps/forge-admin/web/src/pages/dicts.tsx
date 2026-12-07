import { DIALOG_WIDTHS, dictItemsResource, dictTypesResource } from "@/admin";
import { SettingOutlined } from "@ant-design/icons";
import { App, Button, Drawer, List, Typography } from "antd";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "../components/AdminPage";
import { AdminState } from "../components/AdminState";
import { client } from "../forge-client";
import { CrudModalPage } from "./crud-page";

type DictTypeRow = {
  id: string;
  code: string;
  name: string;
};

export function DictsPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const [types, setTypes] = useState<DictTypeRow[]>([]);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [selectedCode, setSelectedCode] = useState<string | null>(null);
  const [manageOpen, setManageOpen] = useState(false);

  const loadTypes = useCallback(async () => {
    setLoading(true);
    try {
      const body = await client.get<{ data: DictTypeRow[] }>("/admin/dict-types?_limit=200");
      const next = body.data ?? [];
      setTypes(next);
      setLoadError(null);
      setSelectedCode((prev) => {
        if (prev && next.some((row) => row.code === prev)) return prev;
        return next[0]?.code ?? null;
      });
    } catch (error) {
      const text = (error as Error).message || t("common.loadFailed");
      setLoadError(text);
      message.error(text);
    } finally {
      setLoading(false);
    }
  }, [message, t]);

  useEffect(() => {
    void loadTypes();
  }, [loadTypes]);

  const selected = useMemo(
    () => types.find((row) => row.code === selectedCode) ?? null,
    [types, selectedCode],
  );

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
            <Button type="link" size="small" onClick={() => void loadTypes()} loading={loading}>
              {t("common.refresh")}
            </Button>
          </div>
          <List
            size="small"
            loading={loading}
            locale={{
              emptyText: loadError ? (
                <AdminState
                  tone="error"
                  title={t("common.loadFailed")}
                  description={loadError}
                  action={
                    <Button type="link" onClick={() => void loadTypes()}>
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
          void loadTypes();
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
