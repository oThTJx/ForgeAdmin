import { theme } from "antd";
import { useTranslation } from "react-i18next";
import {
  CartesianGrid,
  Line,
  LineChart,
  ResponsiveContainer,
  Tooltip as ChartTooltip,
  XAxis,
  YAxis,
} from "recharts";

export type TrendPoint = {
  label: string;
  success: number;
  failed: number;
};

/**
 * Chart library lives in its own lazily imported chunk so the dashboard's
 * stat cards and lists paint without waiting for recharts.
 */
export function LoginTrendChart({
  trend,
  onOpen,
}: {
  trend: TrendPoint[];
  onOpen: () => void;
}) {
  const { t } = useTranslation();
  const { token } = theme.useToken();

  return (
    <ResponsiveContainer width="100%" height={220}>
      <LineChart
        data={trend}
        margin={{ top: 12, right: 12, left: -18, bottom: 0 }}
        style={{ cursor: "pointer" }}
        onClick={onOpen}
      >
        <CartesianGrid
          vertical={false}
          stroke={token.colorBorderSecondary}
          strokeDasharray="2 7"
        />
        <XAxis
          dataKey="label"
          axisLine={false}
          tickLine={false}
          tick={{ fontSize: 12, fill: token.colorTextTertiary }}
          tickMargin={12}
        />
        <YAxis
          allowDecimals={false}
          axisLine={false}
          tickLine={false}
          tick={{ fontSize: 11, fill: token.colorTextTertiary }}
          width={34}
        />
        <ChartTooltip
          cursor={{ stroke: token.colorBorder, strokeDasharray: "3 4" }}
          contentStyle={{
            background: token.colorBgElevated,
            border: `1px solid ${token.colorBorderSecondary}`,
            borderRadius: 6,
            boxShadow: "0 12px 30px rgb(42 33 23 / 10%)",
          }}
        />
        <Line
          type="linear"
          dataKey="success"
          name={t("loginLogs.success")}
          stroke={token.colorPrimary}
          strokeWidth={2.25}
          dot={false}
          activeDot={{ r: 4, strokeWidth: 2, fill: token.colorBgContainer }}
        />
        <Line
          type="linear"
          dataKey="failed"
          name={t("loginLogs.failed")}
          stroke={token.colorText}
          strokeWidth={1.6}
          dot={false}
          activeDot={{ r: 4, strokeWidth: 2, fill: token.colorBgContainer }}
        />
      </LineChart>
    </ResponsiveContainer>
  );
}
