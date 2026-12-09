import { Typography } from "antd";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/components/AdminPage";

/** Temporary shell until Task 21+ pages land. */
export function ShellStubPage({ titleKey }: { titleKey: string }) {
  const { t } = useTranslation();
  return (
    <AdminPage title={t(titleKey)} subtitle={t("ai.shellStubHint")}>
      <Typography.Paragraph type="secondary">{t("ai.shellStubBody")}</Typography.Paragraph>
    </AdminPage>
  );
}

export function ConnectionsPage() {
  return <ShellStubPage titleKey="ai.connectionsTitle" />;
}

export function ModelsPage() {
  return <ShellStubPage titleKey="ai.modelsTitle" />;
}

export function RoutesPage() {
  return <ShellStubPage titleKey="ai.routesTitle" />;
}

export function PromptsPage() {
  return <ShellStubPage titleKey="ai.promptsTitle" />;
}

export function InvocationsPage() {
  return <ShellStubPage titleKey="ai.invocationsTitle" />;
}

export function UsagePage() {
  return <ShellStubPage titleKey="ai.usageTitle" />;
}
