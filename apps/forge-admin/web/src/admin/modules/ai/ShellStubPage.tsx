import { Typography } from "antd";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/components/AdminPage";

/** Temporary shell — unused once Invocations/Usage pages land. Kept for safety. */
export function ShellStubPage({ titleKey }: { titleKey: string }) {
  const { t } = useTranslation();
  return (
    <AdminPage title={t(titleKey)} subtitle={t("ai.shellStubHint")}>
      <Typography.Paragraph type="secondary">{t("ai.shellStubBody")}</Typography.Paragraph>
    </AdminPage>
  );
}
