import { Typography } from "antd";

/**
 * Distribution plan Admin page (feature `module-distribution`).
 * Imported only when `biz.distribution` is present in the generated registry.
 */
export function DistributionPlanList() {
  return (
    <div>
      <Typography.Title level={4}>Distribution plans</Typography.Title>
      <Typography.Paragraph type="secondary">
        Resource <code>distribution.plan</code> — enabled with host feature{" "}
        <code>module-distribution</code>.
      </Typography.Paragraph>
    </div>
  );
}
