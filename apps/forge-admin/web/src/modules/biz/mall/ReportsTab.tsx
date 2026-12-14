import { useQuery } from "@tanstack/react-query";
import { Card, DatePicker, Space, Table, Typography } from "antd";
import type { ColumnsType } from "antd/es/table";
import dayjs from "dayjs";
import type { Dayjs } from "dayjs";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { adminQueryKeys } from "@/core/query/keys";
import { mallApi } from "@/runtime/forge-client";
import type { MallSalesReportRow } from "@/core/http/mall-api";
import { money } from "./shared";

export function ReportsTab() {
  const { t } = useTranslation();
  const [range, setRange] = useState<[Dayjs, Dayjs]>([
    dayjs().subtract(29, "day").startOf("day"),
    dayjs().endOf("day"),
  ]);
  const from = range[0].valueOf();
  const to = range[1].valueOf();
  const reportQuery = useQuery({
    queryKey: adminQueryKeys.mall.salesReport(from, to),
    queryFn: () => mallApi.salesReport(from, to),
  });
  const rows = useMemo(() => reportQuery.data?.data ?? [], [reportQuery.data]);
  const totalsByCurrency = useMemo(() => {
    const map = new Map<
      string,
      { orders: number; gross: number; paid: number; refunded: number }
    >();
    for (const row of rows) {
      const current = map.get(row.currency) ?? {
        orders: 0,
        gross: 0,
        paid: 0,
        refunded: 0,
      };
      current.orders += row.orders;
      current.gross += row.gross_cents;
      current.paid += row.paid_cents;
      current.refunded += row.refunded_cents;
      map.set(row.currency, current);
    }
    return map;
  }, [rows]);

  const columns: ColumnsType<MallSalesReportRow> = [
    { title: t("mall.period"), dataIndex: "period" },
    { title: t("mall.merchant"), dataIndex: "merchant_id" },
    { title: t("mall.currency"), dataIndex: "currency" },
    { title: t("mall.orders"), dataIndex: "orders" },
    {
      title: t("mall.gross"),
      dataIndex: "gross_cents",
      render: (value: number, row) => money(value, row.currency),
    },
    {
      title: t("mall.paid"),
      dataIndex: "paid_cents",
      render: (value: number, row) => money(value, row.currency),
    },
    {
      title: t("mall.refunded"),
      dataIndex: "refunded_cents",
      render: (value: number, row) => money(value, row.currency),
    },
  ];

  return (
    <Card className="fa-card" title={t("mall.salesReport")}>
      <Space style={{ marginBottom: 16 }}>
        <DatePicker.RangePicker
          allowClear={false}
          value={range}
          onChange={(value) => {
            if (value?.[0] && value[1]) setRange([value[0], value[1]]);
          }}
        />
      </Space>
      {[...totalsByCurrency.entries()].map(([currency, totals]) => (
        <Typography.Paragraph type="secondary" key={currency}>
          {t("mall.reportTotals", {
            orders: totals.orders,
            gross: money(totals.gross, currency),
            paid: money(totals.paid, currency),
            refunded: money(totals.refunded, currency),
          })}
        </Typography.Paragraph>
      ))}
      <Table<MallSalesReportRow>
        rowKey={(row) => `${row.period}:${row.merchant_id}`}
        loading={reportQuery.isLoading}
        dataSource={rows}
        columns={columns}
        pagination={{ pageSize: 20, showSizeChanger: false }}
      />
    </Card>
  );
}
