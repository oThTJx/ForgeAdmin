import { ExportOutlined } from "@ant-design/icons";
import { Button, Tooltip } from "antd";
import { useTranslation } from "react-i18next";

const SANDBOX = "allow-scripts allow-forms allow-popups";

export type IframePaneProps = {
  src: string;
  title: string;
};

export function IframePane({ src, title }: IframePaneProps) {
  const { t } = useTranslation();
  return (
    <div className="fa-iframe-pane">
      <div className="fa-iframe-toolbar">
        <span className="fa-iframe-title">{title}</span>
        <Tooltip title={t("layout.openInNewWindow", { defaultValue: "Open in new window" })}>
          <Button
            type="text"
            size="small"
            icon={<ExportOutlined />}
            aria-label={t("layout.openInNewWindow", { defaultValue: "Open in new window" })}
            href={src}
            target="_blank"
            rel="noopener noreferrer"
          />
        </Tooltip>
      </div>
      <iframe
        className="fa-iframe-frame"
        title={title}
        src={src}
        sandbox={SANDBOX}
        referrerPolicy="no-referrer"
      />
    </div>
  );
}
