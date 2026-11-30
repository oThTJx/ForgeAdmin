import { Dropdown, Tabs } from "antd";
import type { MenuProps } from "antd";
import { useTabs } from "../tab-context";

export function MultiTabs() {
  const { tabs, active, openTab, closeTab, closeOthers, closeAll } = useTabs();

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
        items={tabs.map((t) => ({
          key: t.path,
          label: (
            <Dropdown
              trigger={["contextMenu"]}
              menu={{
                items: [
                  {
                    key: "close",
                    label: "关闭",
                    disabled: !t.closable,
                    onClick: () => closeTab(t.path),
                  },
                  {
                    key: "others",
                    label: "关闭其他",
                    onClick: () => closeOthers(t.path),
                  },
                  {
                    key: "all",
                    label: "关闭全部",
                    onClick: () => closeAll(),
                  },
                ] satisfies MenuProps["items"],
              }}
            >
              <span>{t.title}</span>
            </Dropdown>
          ),
          closable: t.closable,
        }))}
      />
    </div>
  );
}
