import {
  AppstoreOutlined,
  BgColorsOutlined,
  CheckOutlined,
  ControlOutlined,
} from "@ant-design/icons";
import { Button, ColorPicker, Drawer, Segmented, Switch, Tabs, Typography } from "antd";
import { useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import {
  DEFAULT_PRIMARY,
  useThemeSettings,
  type ContentWidth,
  type NavMode,
  type SidebarScheme,
  type ThemeMode,
} from "@/runtime/theme-context";
import { useCompactLayout } from "@/ui/compact";

/** Ember leads; the remaining swatches are utility accents, not palette decoration. */
const PRESETS = [
  { value: DEFAULT_PRIMARY, labelKey: "theme.colors.ember" },
  { value: "#df7a49", labelKey: "theme.colors.amber" },
  { value: "#486b72", labelKey: "theme.colors.slate" },
  { value: "#49765d", labelKey: "theme.colors.sage" },
  { value: "#8a6b3e", labelKey: "theme.colors.ochre" },
  { value: "#a84c3d", labelKey: "theme.colors.brick" },
  { value: "#5e6c7a", labelKey: "theme.colors.steel" },
];

export function SettingsDrawer({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { t } = useTranslation();
  const { settings, update, reset } = useThemeSettings();
  const { compact } = useCompactLayout();
  const [activeTab, setActiveTab] = useState("appearance");

  const appearance = (
    <div className="fa-settings-pane">
      <div className="fa-setting-block">
        <Typography.Text strong>{t("theme.mode")}</Typography.Text>
        <Segmented
          block
          value={settings.mode}
          onChange={(value) => update({ mode: value as ThemeMode })}
          options={[
            { label: t("theme.light"), value: "light" },
            { label: t("theme.dark"), value: "dark" },
            { label: t("theme.system"), value: "system" },
          ]}
        />
      </div>

      <div className="fa-setting-block">
        <Typography.Text strong>
          <BgColorsOutlined /> {t("theme.primary")}
        </Typography.Text>
        <div className="fa-swatches">
          {PRESETS.map((color) => {
            const active = settings.primary.toLowerCase() === color.value.toLowerCase();
            return (
              <button
                key={color.value}
                type="button"
                className={`fa-swatch${active ? " is-active" : ""}`}
                style={{ background: color.value }}
                aria-label={t(color.labelKey)}
                title={t(color.labelKey)}
                aria-pressed={active}
                onClick={() => update({ primary: color.value })}
              >
                {active ? <CheckOutlined /> : null}
              </button>
            );
          })}
          <ColorPicker
            value={settings.primary}
            onChangeComplete={(color) => update({ primary: color.toHexString() })}
          />
        </div>
        <Typography.Text type="secondary">{t("theme.contrastHint")}</Typography.Text>
      </div>

      <div className="fa-setting-block">
        <Typography.Text strong>{t("theme.sidebar")}</Typography.Text>
        <div className="fa-scheme-cards">
          {(
            [
              {
                id: "classic" as const,
                sider: "#293033",
                label: t("theme.sidebarClassic"),
                hint: t("theme.sidebarClassicHint"),
              },
              {
                id: "minimal" as const,
                sider: "#f7f2e8",
                label: t("theme.sidebarMinimal"),
                hint: t("theme.sidebarMinimalHint"),
              },
            ] satisfies Array<{
              id: SidebarScheme;
              sider: string;
              label: string;
              hint: string;
            }>
          ).map((scheme) => {
            const active = settings.sidebarScheme === scheme.id;
            return (
              <button
                key={scheme.id}
                type="button"
                className={`fa-scheme-card${active ? " is-active" : ""}`}
                onClick={() => update({ sidebarScheme: scheme.id })}
                aria-pressed={active}
              >
                <div className="fa-scheme-preview" aria-hidden>
                  <div
                    className="fa-scheme-preview-sider"
                    style={{ background: scheme.sider }}
                  />
                  <div className="fa-scheme-preview-main" />
                </div>
                <strong>{scheme.label}</strong>
                <span>{scheme.hint}</span>
              </button>
            );
          })}
        </div>
      </div>
    </div>
  );

  const layout = (
    <div className="fa-settings-pane">
      <div className="fa-setting-block">
        <Typography.Text strong>{t("theme.nav")}</Typography.Text>
        <Segmented
          block
          value={settings.nav}
          onChange={(value) => update({ nav: value as NavMode })}
          options={[
            { label: t("theme.side"), value: "side" },
            { label: t("theme.top"), value: "top" },
            { label: t("theme.mix"), value: "mix" },
          ]}
        />
        <Typography.Text type="secondary">{t("theme.navHint")}</Typography.Text>
      </div>

      <div className="fa-setting-block">
        <Typography.Text strong>{t("theme.contentWidth")}</Typography.Text>
        <Segmented
          block
          value={settings.contentWidth}
          onChange={(value) => update({ contentWidth: value as ContentWidth })}
          options={[
            { label: t("theme.contentFluid"), value: "fluid" },
            { label: t("theme.contentFixed"), value: "fixed" },
          ]}
        />
      </div>
    </div>
  );

  const preferences = (
    <div className="fa-settings-pane">
      <div className="fa-setting-row">
        <div>
          <Typography.Text strong>{t("theme.showTabs")}</Typography.Text>
          <Typography.Paragraph type="secondary">
            {t("theme.showTabsHint")}
          </Typography.Paragraph>
        </div>
        <Switch
          checked={settings.showTabs}
          onChange={(checked) => update({ showTabs: checked })}
        />
      </div>
      <div className="fa-setting-row">
        <div>
          <Typography.Text strong>{t("theme.watermark")}</Typography.Text>
          <Typography.Paragraph type="secondary">
            {t("theme.watermarkHint")}
          </Typography.Paragraph>
        </div>
        <Switch
          checked={settings.watermark}
          onChange={(checked) => update({ watermark: checked })}
        />
      </div>
      <div className="fa-setting-row">
        <div>
          <Typography.Text strong>{t("theme.compact")}</Typography.Text>
          <Typography.Paragraph type="secondary">
            {t("theme.compactHint")}
          </Typography.Paragraph>
        </div>
        <Switch checked={settings.compact} onChange={(checked) => update({ compact: checked })} />
      </div>
    </div>
  );

  const tabLabel = (icon: ReactNode, label: string) => (
    <span className="fa-settings-tab-label">
      {icon}
      {label}
    </span>
  );

  return (
    <Drawer
      title={t("theme.title")}
      width={compact ? "100%" : DIALOG_WIDTHS.settings}
      open={open}
      onClose={onClose}
      className={`fa-settings-drawer${compact ? " is-compact" : ""}`}
      rootClassName={compact ? "fa-settings-drawer is-compact" : "fa-settings-drawer"}
      footer={
        <Button block onClick={reset}>
          {t("theme.reset")}
        </Button>
      }
    >
      <Typography.Paragraph type="secondary" style={{ marginTop: 0 }}>
        {t("layout.settingsHelp")}
      </Typography.Paragraph>
      <Tabs
        className="fa-settings-tabs"
        activeKey={activeTab}
        onChange={setActiveTab}
        items={[
          {
            key: "appearance",
            label: tabLabel(<BgColorsOutlined />, t("theme.tabAppearance")),
            children: appearance,
          },
          {
            key: "layout",
            label: tabLabel(<AppstoreOutlined />, t("theme.tabLayout")),
            children: layout,
          },
          {
            key: "preferences",
            label: tabLabel(<ControlOutlined />, t("theme.tabPreferences")),
            children: preferences,
          },
        ]}
      />
    </Drawer>
  );
}
