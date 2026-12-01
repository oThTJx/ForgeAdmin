import { BgColorsOutlined, CheckOutlined } from "@ant-design/icons";
import { Button, ColorPicker, Divider, Drawer, Segmented, Switch, Typography } from "antd";
import { useTranslation } from "react-i18next";
import { useThemeSettings, type NavMode, type ThemeMode } from "../theme-context";

const PRESETS = ["#1677ff", "#722ed1", "#13c2c2", "#52c41a", "#fa8c16", "#eb2f96"];

export function SettingsDrawer({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { t } = useTranslation();
  const { settings, update, reset } = useThemeSettings();

  return (
    <Drawer
      title={t("theme.title")}
      width={360}
      open={open}
      onClose={onClose}
      className="fa-settings-drawer"
    >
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

      <Divider />

      <div className="fa-setting-block">
        <Typography.Text strong>
          <BgColorsOutlined /> {t("theme.primary")}
        </Typography.Text>
        <div className="fa-swatches">
          {PRESETS.map((color) => (
            <button
              key={color}
              type="button"
              className="fa-swatch"
              style={{ background: color }}
              aria-label={color}
              onClick={() => update({ primary: color })}
            >
              {settings.primary.toLowerCase() === color ? <CheckOutlined /> : null}
            </button>
          ))}
          <ColorPicker
            value={settings.primary}
            onChangeComplete={(color) => update({ primary: color.toHexString() })}
          />
        </div>
      </div>

      <Divider />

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
      </div>

      <Divider />

      <div className="fa-setting-row">
        <Typography.Text strong>{t("theme.compact")}</Typography.Text>
        <Switch checked={settings.compact} onChange={(checked) => update({ compact: checked })} />
      </div>

      <Divider />

      <Button block onClick={reset}>
        {t("theme.reset")}
      </Button>
    </Drawer>
  );
}
