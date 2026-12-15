import { ArrowRightOutlined, ContactsOutlined, TeamOutlined } from "@ant-design/icons";
import { Button } from "antd";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/ui/AdminPage";
import { useTabs } from "@/runtime/tab-context";

type Shortcut = {
  key: string;
  titleKey: string;
  tipKey: string;
  path: string;
  icon: ReactNode;
};

const SHORTCUTS: Shortcut[] = [
  {
    key: "customers",
    titleKey: "crm.workbench.customers",
    tipKey: "crm.workbench.customersTip",
    path: "/biz/crm/customers",
    icon: <TeamOutlined />,
  },
  {
    key: "contacts",
    titleKey: "crm.workbench.contacts",
    tipKey: "crm.workbench.contactsTip",
    path: "/biz/crm/contacts",
    icon: <ContactsOutlined />,
  },
  {
    key: "opportunities",
    titleKey: "crm.workbench.opportunities",
    tipKey: "crm.workbench.opportunitiesTip",
    path: "/biz/crm/opportunities",
    icon: <ArrowRightOutlined />,
  },
];

export default function CrmWorkbenchPage() {
  const { t } = useTranslation();
  const { openTab } = useTabs();

  return (
    <AdminPage>
      <div className="mx-auto flex max-w-3xl flex-col gap-8 py-6">
        <header className="flex flex-col gap-2">
          <h1 className="m-0 text-2xl font-semibold tracking-tight text-[var(--ant-color-text)]">
            {t("crm.workbench.title", { defaultValue: "客户工作台" })}
          </h1>
          <p className="m-0 text-[var(--ant-color-text-secondary)]">
            {t("crm.workbench.subtitle", {
              defaultValue: "从这里进入客户、联系人与商机。",
            })}
          </p>
        </header>
        <ul className="m-0 grid list-none gap-3 p-0 sm:grid-cols-3">
          {SHORTCUTS.map((item) => (
            <li key={item.key}>
              <Button
                type="default"
                className="flex h-auto w-full flex-col items-start gap-2 px-4 py-4 text-left"
                onClick={() => openTab(item.path)}
              >
                <span className="text-lg text-[var(--ant-color-primary)]">{item.icon}</span>
                <span className="font-medium">
                  {t(item.titleKey, {
                    defaultValue:
                      item.key === "customers"
                        ? "客户"
                        : item.key === "contacts"
                          ? "联系人"
                          : "商机",
                  })}
                </span>
                <span className="text-xs font-normal text-[var(--ant-color-text-secondary)]">
                  {t(item.tipKey, {
                    defaultValue: "打开列表",
                  })}
                </span>
              </Button>
            </li>
          ))}
        </ul>
      </div>
    </AdminPage>
  );
}
