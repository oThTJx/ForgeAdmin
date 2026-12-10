import { TranslationOutlined } from "@ant-design/icons";
import { Dropdown, Tooltip } from "antd";
import { client } from "@/runtime/forge-client";
import i18n, { setLocale, type Locale } from "@/core/i18n";

export function LanguageSwitcher() {
  const current: Locale = i18n.language.startsWith("zh") ? "zh-CN" : "en-US";

  const change = async (locale: Locale) => {
    await setLocale(locale);
    try {
      await client.post("/auth/locale", { locale });
    } catch {
      /* unauthenticated or preference still applies locally */
    }
  };

  return (
    <Tooltip title={i18n.t("layout.language")}>
      <Dropdown
        menu={{
          selectable: true,
          selectedKeys: [current],
          items: [
            { key: "zh-CN", label: "简体中文" },
            { key: "en-US", label: "English" },
          ],
          onClick: ({ key }) => void change(key as Locale),
        }}
      >
        <button type="button" className="fa-icon-button" aria-label={i18n.t("a11y.language")}>
          <TranslationOutlined aria-hidden="true" />
        </button>
      </Dropdown>
    </Tooltip>
  );
}
