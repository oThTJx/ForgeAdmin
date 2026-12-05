import { Typography } from "antd";

/**
 * Mall order Admin page (feature `module-mall`).
 * Imported only when `biz.mall` is present in the generated registry.
 */
export function MallOrderList() {
  return (
    <div>
      <Typography.Title level={4}>Mall orders</Typography.Title>
      <Typography.Paragraph type="secondary">
        Resource <code>mall.order</code> — enabled with host feature{" "}
        <code>module-mall</code>.
      </Typography.Paragraph>
    </div>
  );
}
