import { RequireAuth } from "@/app/auth/require-auth";
import { client } from "@/runtime/forge-client";
import type { LoginAppOption } from "@/core/platform/types";
import { Button, Card, Spin, Typography } from "antd";
import { useEffect, useState } from "react";

export default function SelectAppPage() {
  const [apps, setApps] = useState<LoginAppOption[] | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    client
      .get<{ data: LoginAppOption[] }>("/admin/apps")
      .then((res) => {
        if (!cancelled) setApps(res.data ?? []);
      })
      .catch((err: Error) => {
        if (!cancelled) setError(err.message);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const pick = async (app: LoginAppOption) => {
    setBusy(app.app_key);
    setError(null);
    try {
      const res = await client.post<{ home_path?: string | null }>(
        "/admin/session/app",
        { app_key: app.app_key },
      );
      window.location.assign(res.home_path ?? app.home_path);
    } catch (err) {
      setError((err as Error).message);
      setBusy(null);
    }
  };

  return (
    <RequireAuth>
      <div className="fa-select-app">
        <Typography.Title level={4}>选择应用</Typography.Title>
        <Typography.Paragraph type="secondary">
          你被授予多个应用，请选择进入哪一个。
        </Typography.Paragraph>
        {error ? <Typography.Text type="danger">{error}</Typography.Text> : null}
        {apps === null ? (
          <Spin />
        ) : apps.length === 0 ? (
          <Typography.Text type="secondary">没有可用的应用授权。</Typography.Text>
        ) : (
          <div className="fa-select-app-grid">
            {apps.map((app) => (
              <Card key={app.app_key} size="small">
                <Typography.Text strong>{app.title}</Typography.Text>
                <div style={{ marginTop: 12 }}>
                  <Button
                    type="primary"
                    loading={busy === app.app_key}
                    onClick={() => void pick(app)}
                  >
                    进入
                  </Button>
                </div>
              </Card>
            ))}
          </div>
        )}
      </div>
    </RequireAuth>
  );
}
