import { Typography } from "antd";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/components/AdminPage";

/** Temporary shell until later AI Admin pages land. */
export function ShellStubPage({ titleKey }: { titleKey: string }) {
  const { t } = useTranslation();
  return (
    <AdminPage title={t(titleKey)} subtitle={t("ai.shellStubHint")}>
      <Typography.Paragraph type="secondary">{t("ai.shellStubBody")}</Typography.Paragraph>
    </AdminPage>
  );
}

export function InvocationsPage() {
  return <ShellStubPage titleKey="ai.invocationsTitle" />;
}

export function UsagePage() {
  return <ShellStubPage titleKey="ai.usageTitle" />;
}
