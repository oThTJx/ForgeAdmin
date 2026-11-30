import { Dropdown } from "antd";
import { api } from "../api";
import i18n, { setLocale, type Locale } from "./index";

export function LanguageSwitcher() {
  const current: Locale = i18n.language.startsWith("zh") ? "zh-CN" : "en-US";

  const change = async (locale: Locale) => {
    await setLocale(locale);
    if (localStorage.getItem("forge_token")) {
      try {
        await api("/auth/locale", {
          method: "POST",
          body: JSON.stringify({ locale }),
        });
      } catch {
        /* preference will still apply locally */
      }
    }
  };

  return (
    <Dropdown
      menu={{
        items: [
          { key: "zh-CN", label: "中文" },
          { key: "en-US", label: "English" },
        ],
        onClick: ({ key }) => void change(key as Locale),
      }}
    >
      <a style={{ paddingInline: 8, cursor: "pointer" }}>
        {current === "zh-CN" ? "中文" : "English"}
      </a>
    </Dropdown>
  );
}
