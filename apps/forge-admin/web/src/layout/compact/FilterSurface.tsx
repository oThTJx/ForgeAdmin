import { FilterOutlined } from "@ant-design/icons";
import { Badge, Button, Drawer, Space } from "antd";
import type { ReactNode } from "react";

export function FilterSurface({
  compact,
  activeCount,
  title,
  children,
  onApply,
  onReset,
  open,
  onOpenChange,
  applyLabel = "Apply",
  resetLabel = "Reset",
  filtersLabel = "Filters",
}: {
  compact: boolean;
  activeCount: number;
  title?: ReactNode;
  children: ReactNode;
  onApply: () => void;
  onReset: () => void;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  applyLabel?: string;
  resetLabel?: string;
  filtersLabel?: string;
}): ReactNode {
  if (!compact) return null;

  return (
    <>
      <Button
        className="fa-filter-trigger"
        icon={<FilterOutlined aria-hidden />}
        onClick={() => onOpenChange(true)}
      >
        {filtersLabel}
        {activeCount > 0 ? <Badge count={activeCount} overflowCount={99} /> : null}
      </Button>
      <Drawer
        title={title ?? filtersLabel}
        open={open}
        onClose={() => onOpenChange(false)}
        placement="bottom"
        height="auto"
        className="fa-filter-drawer fa-sheet-drawer"
        rootClassName="fa-filter-drawer fa-sheet-drawer"
        footer={
          <div className="fa-overlay-footer is-compact">
            <Button onClick={onReset}>{resetLabel}</Button>
            <Button
              type="primary"
              onClick={() => {
                onApply();
                onOpenChange(false);
              }}
            >
              {applyLabel}
            </Button>
          </div>
        }
      >
        <Space direction="vertical" size={16} style={{ width: "100%" }}>
          {children}
        </Space>
      </Drawer>
    </>
  );
}
