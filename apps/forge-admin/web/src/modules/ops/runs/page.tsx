import { ReloadOutlined, PlayCircleOutlined } from "@ant-design/icons";
import { App, Button, Drawer, Form, Input, Modal, Select, Space, Table, Tag, Typography } from "antd";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { adminQueryKeys } from "@/core/query/keys";
import { useCallback, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/ui/AdminPage";
import { AdminState } from "@/ui/AdminState";
import { adminApi } from "@/runtime/forge-client";
import { ListSurfacePending } from "@/ui/list-surface";
import { tableLoading } from "@/runtime/table-loading";
import { useAsyncResource } from "@/runtime/use-async-resource";
import type { RunArtifactRow, RunRow, RunStepRow } from "@/core/http/admin-api";

export default function RunsPage() {
  const { t } = useTranslation();
  const { message, modal } = App.useApp();
  const resource = useAsyncResource(
    adminQueryKeys.runs.list(),
    useCallback(async () => {
      const [body, kindBody] = await Promise.all([
        adminApi.runs.list({ page: 1, pageSize: 100 }),
        adminApi.runs.kinds().catch(() => ({ data: [] as string[], total: 0 })),
      ]);
      return { rows: body.data ?? [], kinds: kindBody.data ?? [] };
    }, []),
    { rows: [] as RunRow[], kinds: [] as string[] },
    { onError: (text) => message.error(text) },
  );
  const rows = resource.data.rows;
  const kinds = resource.data.kinds;
  const [detail, setDetail] = useState<RunRow | null>(null);
  const [steps, setSteps] = useState<RunStepRow[]>([]);
  const [artifacts, setArtifacts] = useState<RunArtifactRow[]>([]);
  const [startOpen, setStartOpen] = useState(false);
  const [form] = Form.useForm<{ kind: string; input?: string }>();

  const kindOptions = kinds.map((kind) => ({
    value: kind,
    label: kind === "case.analysis" ? `${kind} (Proof)` : kind,
  }));

  const openDetail = async (row: RunRow) => {
    setDetail(row);
    try {
      const [full, stepBody, artBody] = await Promise.all([
        adminApi.runs.get(row.id),
        adminApi.runs.steps(row.id),
        adminApi.runs.artifacts(row.id),
      ]);
      setDetail(full.data);
      setSteps(stepBody.data ?? []);
      setArtifacts(artBody.data ?? []);
    } catch (e) {
      message.error((e as Error).message);
    }
  };

  const onStart = async () => {
    const values = await form.validateFields();
    let input: unknown = {};
    if (values.input?.trim()) {
      try {
        input = JSON.parse(values.input);
      } catch {
        message.error(t("runs.invalidJson"));
        return;
      }
    }
    try {
      const res = await adminApi.runs.start({ kind: values.kind, input });
      message.success(t("runs.started", { id: res.run_id }));
      setStartOpen(false);
      form.resetFields();
      await resource.reload();
    } catch (e) {
      message.error((e as Error).message);
    }
  };

  const onReview = (decision: "approve" | "reject") => {
    if (!detail) return;
    modal.confirm({
      title: t(decision === "approve" ? "runs.approveTitle" : "runs.rejectTitle"),
      content: t("runs.reviewBody", { id: detail.id }),
      okText: t(decision === "approve" ? "runs.approve" : "runs.reject"),
      okButtonProps: { danger: decision === "reject" },
      onOk: async () => {
        try {
          await adminApi.runs.review(detail.id, { decision });
          message.success(t("runs.reviewed"));
          await openDetail(detail);
          await resource.reload();
        } catch (e) {
          message.error((e as Error).message);
        }
      },
    });
  };

  const onRestart = async () => {
    if (!detail) return;
    try {
      await adminApi.runs.restart(detail.id);
      message.success(t("runs.restarted"));
      await openDetail(detail);
      await resource.reload();
    } catch (e) {
      message.error((e as Error).message);
    }
  };

  return (
    <AdminPage title={t("runs.title")} subtitle={t("runs.subtitle")}>
      <Space style={{ marginBottom: 16 }}>
        <Button type="primary" icon={<PlayCircleOutlined />} onClick={() => setStartOpen(true)}>
          {t("runs.start")}
        </Button>
        <Button icon={<ReloadOutlined />} onClick={() => void resource.reload()} loading={resource.loading}>
          {t("common.refresh")}
        </Button>
      </Space>

      <div className="fa-card fa-table-card">
        <Table
          className="fa-protable"
          rowKey="id"
          loading={tableLoading(
            resource.loading,
            resource.initialLoading && rows.length === 0,
          )}
          dataSource={rows}
          scroll={{ x: "max-content" }}
          locale={{
            emptyText:
              resource.initialLoading && rows.length === 0 ? (
                <ListSurfacePending />
              ) : resource.error ? (
                <AdminState
                  tone="error"
                  title={t("common.loadFailed")}
                  description={resource.error}
                  action={
                    <Button onClick={() => void resource.reload()}>{t("common.retry")}</Button>
                  }
                />
              ) : (
                t("runs.empty")
              ),
          }}
          columns={[
            { title: t("runs.id"), dataIndex: "id", ellipsis: true },
            { title: t("runs.kind"), dataIndex: "kind" },
            {
              title: t("runs.status"),
              dataIndex: "status",
              render: (status: string) => <Tag>{status}</Tag>,
            },
            { title: t("runs.step"), dataIndex: "current_step" },
            {
              title: t("common.operations"),
              key: "actions",
              render: (_: unknown, row: RunRow) => (
                <Button type="link" onClick={() => void openDetail(row)}>
                  {t("common.view")}
                </Button>
              ),
            },
          ]}
        />
      </div>

      <Drawer
        open={!!detail}
        size={DIALOG_WIDTHS.detailDrawer}
        title={detail ? t("runs.detailTitle", { id: detail.id }) : ""}
        onClose={() => setDetail(null)}
        extra={
          detail ? (
            <Space>
              <Button onClick={() => void onRestart()}>{t("runs.restart")}</Button>
              <Button onClick={() => onReview("approve")}>{t("runs.approve")}</Button>
              <Button danger onClick={() => onReview("reject")}>
                {t("runs.reject")}
              </Button>
            </Space>
          ) : null
        }
      >
        {detail ? (
          <Space orientation="vertical" style={{ width: "100%" }} size="large">
            <Typography.Paragraph>
              <Typography.Text type="secondary">{t("runs.kind")}: </Typography.Text>
              {detail.kind}
              <br />
              <Typography.Text type="secondary">{t("runs.status")}: </Typography.Text>
              {detail.status}
              <br />
              <Typography.Text type="secondary">{t("runs.createdBy")}: </Typography.Text>
              {detail.created_by || "-"}
            </Typography.Paragraph>
            <div>
              <Typography.Title level={5}>{t("runs.steps")}</Typography.Title>
              <Table
                size="small"
                pagination={false}
                rowKey={(_, i) => String(i)}
                dataSource={steps}
                columns={[
                  { title: "#", dataIndex: "index", width: 64 },
                  { title: t("runs.status"), dataIndex: "status" },
                ]}
              />
            </div>
            <div>
              <Typography.Title level={5}>{t("runs.artifacts")}</Typography.Title>
              <Table
                size="small"
                pagination={false}
                rowKey="id"
                dataSource={artifacts}
                columns={[
                  { title: t("runs.id"), dataIndex: "id", ellipsis: true },
                  { title: t("runs.name"), dataIndex: "name" },
                  { title: t("runs.version"), dataIndex: "version", width: 80 },
                ]}
              />
            </div>
          </Space>
        ) : null}
      </Drawer>

      <Modal
        open={startOpen}
        title={t("runs.start")}
        width={DIALOG_WIDTHS.smallModal}
        okText={t("runs.start")}
        cancelText={t("common.cancel")}
        onOk={() => void onStart()}
        onCancel={() => setStartOpen(false)}
      >
        <Form
          form={form}
          layout="vertical"
          requiredMark="optional"
          initialValues={{ kind: kinds[0] }}
          key={kinds.join("|") || "none"}
        >
          <Form.Item name="kind" label={t("runs.kind")} rules={[{ required: true }]}>
            <Select
              options={kindOptions}
              placeholder={
                kindOptions.length ? undefined : t("runs.noKinds")
              }
              disabled={!kindOptions.length}
            />
          </Form.Item>
          <Form.Item name="input" label={t("runs.inputJson")}>
            <Input.TextArea rows={6} placeholder='{"case":"demo"}' />
          </Form.Item>
        </Form>
      </Modal>
    </AdminPage>
  );
}
