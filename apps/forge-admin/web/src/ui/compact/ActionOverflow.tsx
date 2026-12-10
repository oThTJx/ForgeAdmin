import { MoreOutlined } from "@ant-design/icons";
import { Button, Dropdown, Space } from "antd";
import type { MenuProps } from "antd";
import type { ReactNode } from "react";

export type ActionPriority = "primary" | "secondary" | "tertiary";

export type OverflowAction = {
  key: string;
  priority: ActionPriority;
  label: ReactNode;
  icon?: ReactNode;
  danger?: boolean;
  disabled?: boolean;
  onClick?: () => void;
  /** When set, render this node instead of a Button (e.g. Upload wrapper). */
  node?: ReactNode;
};

function isInline(action: OverflowAction, compact: boolean): boolean {
  if (action.priority === "primary") return true;
  if (!compact && action.priority === "secondary") return true;
  return false;
}

/**
 * Map overflow metadata → Ant Design button type.
 *
 * Destructive actions must never receive the primary fill, even when a caller
 * sets `priority: "primary"` together with `danger: true`. That combination is
 * treated as “keep inline, paint as default+danger” — not a silent quirk.
 */
export function overflowButtonType(
  action: Pick<OverflowAction, "priority" | "danger">,
): "primary" | "default" {
  if (action.danger) return "default";
  return action.priority === "primary" ? "primary" : "default";
}

export function ActionOverflow({
  compact,
  actions,
  moreLabel = "More",
}: {
  compact: boolean;
  actions: OverflowAction[];
  moreLabel?: string;
}): ReactNode {
  const visible = actions.filter(Boolean);
  const inline = visible.filter((action) => isInline(action, compact));
  const folded = visible.filter((action) => !isInline(action, compact));

  const menuItems: MenuProps["items"] = folded
    .filter((action) => action.onClick || action.node)
    .map((action) => ({
      key: action.key,
      icon: action.icon,
      danger: action.danger,
      disabled: action.disabled,
      label: action.label,
      onClick: action.onClick ? () => action.onClick?.() : undefined,
    }));

  return (
    <Space size={8} wrap className="fa-action-overflow">
      {inline.map((action) =>
        action.node ? (
          <span key={action.key} className="fa-action-overflow-node">
            {action.node}
          </span>
        ) : (
          <Button
            key={action.key}
            type={overflowButtonType(action)}
            danger={action.danger}
            disabled={action.disabled}
            icon={action.icon}
            onClick={action.onClick}
          >
            {action.label}
          </Button>
        ),
      )}
      {folded.length ? (
        <Dropdown menu={{ items: menuItems }} trigger={["click"]} placement="bottomRight">
          <Button icon={<MoreOutlined aria-hidden />} aria-label={moreLabel} aria-haspopup="menu">
            {moreLabel}
          </Button>
        </Dropdown>
      ) : null}
    </Space>
  );
}
