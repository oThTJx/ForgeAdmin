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
import { api } from "../api";

export function DashboardPage() {
  const [stats, setStats] = useState<Record<string, number>>({});
  const { data: identity } = useGetIdentity<{ id?: string }>();

  useEffect(() => {
    let cancelled = false;
    void api<{ data: Record<string, number> }>("/admin/dashboard")
      .then((b) => {
        if (!cancelled) setStats(b.data ?? {});
      })
      .catch((e: Error) => {
        if (!cancelled) message.error(e.message || "工作台加载失败");
      });
    return () => {
      cancelled = true;
    };
  }, [identity?.id]);

  const cards = [
    { key: "users", label: "用户", icon: <UserOutlined />, tip: "系统用户数" },
    { key: "roles", label: "角色", icon: <TeamOutlined />, tip: "角色数量" },
    {
      key: "sessions",
      label: "在线会话",
      icon: <CloudServerOutlined />,
      tip: "当前有效 Session",
    },
    {
      key: "login_today",
      label: "今日登录",
      icon: <AuditOutlined />,
      tip: "今日成功登录次数",
    },
    { key: "menus", label: "菜单", icon: <TeamOutlined />, tip: "菜单节点" },
    {
      key: "login_logs",
      label: "登录日志",
      icon: <AuditOutlined />,
      tip: "累计登录日志",
    },
  ];

  return (
    <PageContainer
      header={{
        title: "工作台",
        subTitle: "菜单与模块由 forge-plugin-* 贡献，壳采用 Ant Design Pro",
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
        title="产品说明"
        statistic={{
          title: "扩展方式",
          value: "写插件挂契约（非代码生成器）",
          description: "Host: apps/forge-admin",
        }}
      />
    </PageContainer>
  );
}
