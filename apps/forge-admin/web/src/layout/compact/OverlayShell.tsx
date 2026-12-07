import { Drawer, Modal, Space } from "antd";
import { useEffect, type ReactNode } from "react";

export type OverlayKind = "form" | "detail" | "confirm" | "sheet";

export function OverlayShell({
  compact,
  kind,
  open,
  title,
  onClose,
  width,
  children,
  footer,
  confirmLoading,
  destroyOnClose,
  forceRender,
}: {
  compact: boolean;
  kind: OverlayKind;
  open: boolean;
  title: ReactNode;
  onClose: () => void;
  width?: number | string;
  children: ReactNode;
  footer?: ReactNode;
  confirmLoading?: boolean;
  destroyOnClose?: boolean;
  forceRender?: boolean;
}): ReactNode {
  useEffect(() => {
    if (!open || !compact || kind === "confirm") return;
    const vv = window.visualViewport;
    if (!vv) return;
    const sync = () => {
      const inset = Math.max(0, window.innerHeight - vv.height - vv.offsetTop);
      document.documentElement.style.setProperty("--fa-vv-offset", `${inset}px`);
    };
    sync();
    vv.addEventListener("resize", sync);
    vv.addEventListener("scroll", sync);
    return () => {
      vv.removeEventListener("resize", sync);
      vv.removeEventListener("scroll", sync);
      document.documentElement.style.removeProperty("--fa-vv-offset");
    };
  }, [compact, kind, open]);

  if (kind === "confirm") {
    return (
      <Modal
        title={title}
        open={open}
        onCancel={onClose}
        onOk={onClose}
        confirmLoading={confirmLoading}
        destroyOnClose={destroyOnClose}
        forceRender={forceRender}
        width={compact ? undefined : width}
        className={compact ? "fa-overlay-shell is-compact fa-overlay-confirm" : "fa-overlay-shell"}
        footer={footer}
      >
        {children}
      </Modal>
    );
  }

  const useSheet = compact && kind === "sheet";
  const drawerWidth = compact ? "100%" : width;
  const footerNode = footer ? (
    <div className={`fa-overlay-footer${compact ? " is-compact" : ""}`}>
      {typeof footer === "object" ? footer : <Space>{footer}</Space>}
    </div>
  ) : undefined;

  const shellClass = `fa-overlay-shell${compact ? " is-compact" : ""}${useSheet ? " fa-sheet-drawer" : ""}`;

  return (
    <Drawer
      title={title}
      open={open}
      onClose={onClose}
      width={useSheet ? undefined : drawerWidth}
      height={useSheet ? "auto" : undefined}
      placement={useSheet ? "bottom" : "right"}
      destroyOnClose={destroyOnClose}
      forceRender={forceRender}
      className={shellClass}
      rootClassName={shellClass}
      footer={footerNode}
    >
      {children}
    </Drawer>
  );
}
