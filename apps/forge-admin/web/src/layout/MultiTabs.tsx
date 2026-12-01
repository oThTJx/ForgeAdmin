import { HomeOutlined } from "@ant-design/icons";
import { Dropdown, Tabs } from "antd";
import type { MenuProps } from "antd";
import { useTranslation } from "react-i18next";
import { resolveI18n } from "../i18n";
import { useTabs } from "../tab-context";

export function MultiTabs() {
  const { tabs, active, openTab, closeTab, closeOthers, closeAll } = useTabs();
  const { t } = useTranslation();

  if (!tabs.length) return null;

  return (
    <div className="fa-multi-tabs">
      <Tabs
        type="editable-card"
        hideAdd
        size="small"
        activeKey={active}
        onChange={(key) => openTab(key)}
        onEdit={(key, action) => {
          if (action === "remove" && typeof key === "string") closeTab(key);
        }}
        items={tabs.map((tab, index) => ({
          key: tab.path,
          label: (
            <Dropdown
              trigger={["contextMenu"]}
              menu={{
                items: [
                  {
                    key: "close",
                    label: t("common.close"),
                    disabled: !tab.closable,
                    onClick: () => closeTab(tab.path),
                  },
                  {
                    key: "others",
                    label: t("common.closeOthers"),
                    onClick: () => closeOthers(tab.path),
                  },
                  {
                    key: "all",
                    label: t("common.closeAll"),
                    onClick: () => closeAll(),
                  },
                ] satisfies MenuProps["items"],
              }}
            >
              <span className="fa-tab-label">
                {index === 0 ? <HomeOutlined /> : null}
                {resolveI18n(tab.title_i18n, tab.title)}
              </span>
            </Dropdown>
          ),
          closable: tab.closable,
        }))}
      />
    </div>
  );
}
