import {
  AuditOutlined,
  CloudServerOutlined,
  TeamOutlined,
  UserOutlined,
} from "@ant-design/icons";
import { PageContainer, StatisticCard } from "@ant-design/pro-components";
import { useGetIdentity } from "@refinedev/core";
import { Col, Row, message } from "antd";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";

export function DashboardPage() {
  const [stats, setStats] = useState<Record<string, number>>({});
  const { t } = useTranslation();
  const { data: identity } = useGetIdentity<{ id?: string }>();

  useEffect(() => {
    let cancelled = false;
    void api<{ data: Record<string, number> }>("/admin/dashboard")
      .then((b) => {
        if (!cancelled) setStats(b.data ?? {});
      })
      .catch((e: Error) => {
        if (!cancelled) message.error(e.message || t("dashboard.loadFailed"));
      });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [identity?.id]);

  const cards = [
    { key: "users", label: t("dashboard.users"), icon: <UserOutlined />, tip: t("dashboard.usersTip") },
    { key: "roles", label: t("dashboard.roles"), icon: <TeamOutlined />, tip: t("dashboard.rolesTip") },
    {
      key: "sessions",
      label: t("dashboard.sessions"),
      icon: <CloudServerOutlined />,
      tip: t("dashboard.sessionsTip"),
    },
    {
      key: "login_today",
      label: t("dashboard.loginToday"),
      icon: <AuditOutlined />,
      tip: t("dashboard.loginTodayTip"),
    },
    { key: "menus", label: t("dashboard.menus"), icon: <TeamOutlined />, tip: t("dashboard.menusTip") },
    {
      key: "login_logs",
      label: t("dashboard.loginLogs"),
      icon: <AuditOutlined />,
      tip: t("dashboard.loginLogsTip"),
    },
  ];

  return (
    <PageContainer
      header={{
        title: t("dashboard.title"),
        subTitle: t("dashboard.subtitle"),
      }}
    >
      <Row gutter={[16, 16]}>
        {cards.map((c) => (
          <Col xs={24} sm={12} md={8} lg={4} key={c.key}>
            <StatisticCard
              statistic={{
                title: c.label,
                value: stats[c.key] ?? 0,
                icon: c.icon,
                tip: c.tip,
              }}
            />
          </Col>
        ))}
      </Row>
      <StatisticCard
        style={{ marginTop: 16 }}
        title={t("dashboard.productDesc")}
        statistic={{
          title: t("dashboard.extensionTitle"),
          value: t("dashboard.extensionValue"),
          description: "Host: apps/forge-admin",
        }}
      />
    </PageContainer>
  );
}
