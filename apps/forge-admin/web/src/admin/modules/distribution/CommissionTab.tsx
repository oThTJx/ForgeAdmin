import { Typography } from "antd";

/**
 * Commission tab mounted into `mall.order.detail` when distribution is enabled.
 */
export function DistributionCommissionTab() {
  return (
    <div data-testid="distribution-commission-tab">
      <Typography.Title level={5}>Commission</Typography.Title>
      <Typography.Paragraph type="secondary">
        Slot <code>mall.order.detail</code> / component{" "}
        <code>biz.distribution.commission</code>
      </Typography.Paragraph>
    </div>
  );
}
