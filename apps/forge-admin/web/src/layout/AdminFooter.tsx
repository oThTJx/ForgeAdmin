import { useTranslation } from "react-i18next";

const LICENSE_URL = "https://gitee.com/uking/base-admin/blob/master/LICENSE";

export function AdminFooter() {
  const { t } = useTranslation();
  const year = new Date().getFullYear();

  return (
    <footer className="fa-app-footer" aria-label={t("layout.footerLabel")}>
      <a href={LICENSE_URL} target="_blank" rel="noopener noreferrer">
        {t("layout.copyright", { year })}
      </a>
    </footer>
  );
}
