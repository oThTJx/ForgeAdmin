export type I18nBundle = Record<string, string>;

export type LocaleBundles = {
  "en-US": I18nBundle;
  "zh-CN": I18nBundle;
};

const enUS: I18nBundle = {
  "errors.unauthorized": "Unauthorized",
  "errors.invalid_credentials": "Incorrect username or password",
  "errors.forbidden": "Forbidden",
  "admin.savedViews.invalidColumn": "Column is not available for this view",
};

const zhCN: I18nBundle = {
  "errors.unauthorized": "未登录或会话已失效",
  "errors.invalid_credentials": "用户名或密码错误",
  "errors.forbidden": "无权限",
  "admin.savedViews.invalidColumn": "当前视图不可使用该列",
};

export const DEFAULT_I18N_BUNDLES: LocaleBundles = {
  "en-US": enUS,
  "zh-CN": zhCN,
};

export function translateBundle(
  bundles: LocaleBundles,
  locale: keyof LocaleBundles,
  key: string,
  fallback?: string,
): string {
  return bundles[locale]?.[key] ?? bundles["en-US"]?.[key] ?? fallback ?? key;
}
