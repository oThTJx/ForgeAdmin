import {
  DeleteOutlined,
  EditOutlined,
  PlusOutlined,
  ReloadOutlined,
  RocketOutlined,
} from "@ant-design/icons";
import { useIdentity } from "@/core/auth/identity";
import {
  type JobSchedule,
  type JobsSnapshot,
  type JobEnvelope,
  type JobRun,
} from "@/core/platform/types";
import { hasPermission } from "@/core/resources/resource-registry";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { adminQueryKeys } from "@/core/query/keys";
import { AdminPage } from "@/ui/AdminPage";
import { AdminState } from "@/ui/AdminState";
import {
  App,
  Button,
  Card,
  Drawer,
  Form,
  Input,
  Modal,
  Select,
  Space,
  Switch,
  Table,
  Tabs,
  Tag,
} from "antd";
import { useCallback, useState } from "react";
import { useTranslation } from "react-i18next";
import { adminApi } from "@/runtime/forge-client";
import { ListSurfacePending } from "@/ui/list-surface";
import { tableLoading } from "@/runtime/table-loading";
import { useAsyncResource } from "@/runtime/use-async-resource";

type EnqueueForm = { name: string; payload?: string };

function formatUnix(secs?: number | null) {
  if (secs == null || secs <= 0) return "-";
  return new Date(secs * 1000).toLocaleString();
}

function JobRunsPanel() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const [status, setStatus] = useState<string | undefined>();
  const [name, setName] = useState("");
  const [nameFilter, setNameFilter] = useState("");
  const [page, setPage] = useState(1);
  const [detail, setDetail] = useState<JobRun | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const pageSize = 20;
  const resource = useAsyncResource(
    adminQueryKeys.jobs.runs({ status: status ?? "", name: nameFilter, page }),
    useCallback(
      async () =>
        (
          await adminApi.jobRuns({
            status: status || undefined,
            name: nameFilter || undefined,
            page,
            pageSize,
          })
        ).data,
      [status, nameFilter, page],
    ),
    { total: 0, items: [] as JobRun[] },
    { onError: (text) => message.error(text) },
  );
  const data = resource.data;

  const openDetail = async (row: JobRun) => {
    setDetail(row);
    setDetailLoading(true);
    try {
      const res = await adminApi.jobRun(row.id);
      setDetail(res.data);
    } catch (err) {
      message.error(err instanceof Error ? err.message : String(err));
    } finally {
      setDetailLoading(false);
    }
  };

  return (
    <Card variant="borderless" className="fa-card">
      <Space style={{ marginBottom: 12 }} wrap>
        <Select
          allowClear
          placeholder={t("jobs.status")}
          style={{ width: 180 }}
          value={status}
          onChange={(value) => {
            setStatus(value);
            setPage(1);
          }}
          options={[
            { value: "running", label: "running" },
            { value: "succeeded", label: "succeeded" },
            { value: "failed", label: "failed" },
            { value: "dead", label: "dead" },
            { value: "cancelled", label: "cancelled" },
            { value: "lease_lost", label: "lease_lost" },
          ]}
        />
        <Input.Search
          allowClear
          placeholder={t("jobs.job")}
          style={{ width: 220 }}
          value={name}
          onChange={(e) => setName(e.target.value)}
          onSearch={(value) => {
            setNameFilter(value.trim());
            setPage(1);
          }}
        />
        <Button onClick={() => void resource.reload()}>{t("common.refresh")}</Button>
      </Space>
      <Table<JobRun>
        rowKey="id"
        loading={tableLoading(
          resource.loading,
          resource.initialLoading && data.items.length === 0,
        )}
        dataSource={data.items}
        onRow={(row) => ({
          onClick: () => void openDetail(row),
          style: { cursor: "pointer" },
        })}
        pagination={{
          current: page,
          pageSize,
          total: data.total,
          onChange: setPage,
        }}
        columns={[
          { title: t("jobs.job"), dataIndex: "name" },
          { title: t("jobs.status"), dataIndex: "status", width: 120 },
          { title: t("jobs.delivery"), dataIndex: "delivery", width: 100 },
          { title: t("jobs.attempt"), dataIndex: "attempt", width: 100 },
          { title: t("jobs.worker"), dataIndex: "worker_id", ellipsis: true },
          {
            title: t("jobs.startedAt"),
            dataIndex: "started_at",
            width: 180,
            render: (v?: number) => formatUnix(v),
          },
          {
            title: t("jobs.duration"),
            dataIndex: "duration_ms",
            width: 120,
            render: (v?: number | null) => (v == null ? "-" : `${v}ms`),
          },
          {
            title: t("jobs.scheduleId"),
            dataIndex: "schedule_id",
            ellipsis: true,
            render: (v?: string | null) => v ?? "-",
          },
          {
            title: t("common.message"),
            dataIndex: "error",
            ellipsis: true,
            render: (v?: string | null) => v ?? "-",
          },
        ]}
      />
      <Drawer
        open={!!detail}
        title={detail?.id}
        size={DIALOG_WIDTHS.detailDrawer}
        onClose={() => setDetail(null)}
      >
        {detailLoading ? (
          <ListSurfacePending />
        ) : detail ? (
          <pre style={{ whiteSpace: "pre-wrap", margin: 0 }}>
            {JSON.stringify(detail, null, 2)}
          </pre>
        ) : null}
      </Drawer>
    </Card>
  );
}

const EMPTY_SNAPSHOT: JobsSnapshot = {
  definitions: [],
  schedules: [],
  recent: [],
  dead_letters: [],
  backlog: { pending: 0, running: 0, retrying: 0, failed: 0 },
  scheduler_failures: [],
};
type ScheduleForm = {
  job: string;
  cron: string;
  timezone?: string;
  payload?: string;
  enabled?: boolean;
};

function formatNextRun(unix?: number | null): string {
  if (!unix) return "-";
  try {
    return new Date(unix * 1000).toLocaleString();
  } catch {
    return String(unix);
  }
}

export default function JobsPage() {
  const { t } = useTranslation();
  const { message, modal } = App.useApp();
  const { data: identity } = useIdentity();
  const permissions = identity?.permissions ?? [];
  const allowEnqueue = hasPermission(permissions, "task", "enqueue");
  const allowSchedule = hasPermission(permissions, "task", "schedule");
  const resource = useAsyncResource(
    adminQueryKeys.jobs.snapshot(),
    useCallback(async () => (await adminApi.jobs()).data, []),
    EMPTY_SNAPSHOT,
    { onError: (text) => message.error(text) },
  );
  const snapshot = resource.data;
  const [enqueueOpen, setEnqueueOpen] = useState(false);
  const [scheduleOpen, setScheduleOpen] = useState(false);
  const [editing, setEditing] = useState<JobSchedule | null>(null);
  const [enqueueForm] = Form.useForm<EnqueueForm>();
  const [scheduleForm] = Form.useForm<ScheduleForm>();

  const parsePayload = (value?: string): unknown | null => {
    if (!value?.trim()) return {};
    try {
      return JSON.parse(value);
    } catch {
      message.error(t("jobs.payloadInvalid"));
      return null;
    }
  };

  const enqueue = async () => {
    const values = await enqueueForm.validateFields();
    const payload = parsePayload(values.payload);
    if (payload === null) return;
    try {
      await adminApi.enqueueJob(values.name, payload);
      message.success(t("jobs.enqueued"));
      setEnqueueOpen(false);
      enqueueForm.resetFields();
      await resource.reload();
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  const openSchedule = (row?: JobSchedule) => {
    setEditing(row ?? null);
    scheduleForm.setFieldsValue(
      row
        ? {
            job: row.job,
            cron: row.cron,
            timezone: row.timezone ?? "UTC",
            payload: JSON.stringify(row.payload ?? {}),
            enabled: row.enabled,
          }
        : {
            job: undefined,
            cron: "* * * * *",
            timezone: "UTC",
            payload: "{}",
            enabled: true,
          },
    );
    setScheduleOpen(true);
  };

  const saveSchedule = async () => {
    const values = await scheduleForm.validateFields();
    const payload = parsePayload(values.payload);
    if (payload === null) return;
    const body = {
      job: values.job,
      cron: values.cron,
      timezone: values.timezone?.trim() || "UTC",
      payload,
      enabled: Boolean(values.enabled),
    };
    try {
      if (editing) await adminApi.updateSchedule(editing.id, body);
      else await adminApi.createSchedule(body);
      message.success(t("common.saved"));
      setScheduleOpen(false);
      await resource.reload();
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  const jobOptions = snapshot.definitions.map((definition) => ({
    label: definition.name,
    value: definition.name,
  }));

  const tabs = [
    {
      key: "schedules",
      label: t("jobs.schedules"),
      children: (
        <Card
          variant="borderless"
          className="fa-card"
          extra={
            allowSchedule ? (
              <Button type="primary" size="small" icon={<PlusOutlined />} onClick={() => openSchedule()}>
                {t("jobs.newSchedule")}
              </Button>
            ) : null
          }
        >
          <Table<JobSchedule>
            className="fa-protable"
            rowKey="id"
            loading={tableLoading(
              resource.loading,
              resource.initialLoading && snapshot.schedules.length === 0,
            )}
            dataSource={snapshot.schedules}
            pagination={false}
            locale={{
              emptyText:
                resource.initialLoading && snapshot.schedules.length === 0 ? (
                  <ListSurfacePending />
                ) : resource.error ? (
                  <AdminState
                    tone="error"
                    title={t("common.loadFailed")}
                    description={resource.error}
                    action={<Button onClick={() => void resource.reload()}>{t("common.retry")}</Button>}
                  />
                ) : (
                  <AdminState
                    title={t("jobs.scheduleEmpty")}
                    description={t("jobs.scheduleEmptyBody")}
                  />
                ),
            }}
            columns={[
              { title: t("jobs.job"), dataIndex: "job" },
              { title: t("jobs.cron"), dataIndex: "cron", render: (value: string) => <Tag>{value}</Tag> },
              {
                title: t("jobs.timezone"),
                dataIndex: "timezone",
                width: 140,
                render: (value?: string) => value || "UTC",
              },
              {
                title: t("jobs.nextRun"),
                dataIndex: "next_run_unix",
                width: 180,
                render: (value?: number | null) => formatNextRun(value),
              },
              {
                title: t("jobs.enabled"),
                dataIndex: "enabled",
                width: 110,
                render: (value: boolean) =>
                  value ? <Tag color="success">{t("common.enabled")}</Tag> : <Tag>{t("common.disabled")}</Tag>,
              },
              {
                title: t("jobs.payload"),
                render: (_, row) => <code className="fa-code">{JSON.stringify(row.payload ?? {})}</code>,
              },
              {
                title: t("common.operations"),
                width: 280,
                render: (_, row) => (
                  <Space wrap>
                    <Button size="small" type="link" icon={<RocketOutlined />} onClick={() =>
                      adminApi
                        .runScheduleNow(row.id)
                        .then(() => {
                          message.success(t("jobs.ranNow"));
                          void resource.reload();
                        })
                        .catch((error: Error) => message.error(error.message))
                    }>
                      {t("jobs.runNow")}
                    </Button>
                    <Button
                      size="small"
                      type="link"
                      onClick={() =>
                        (row.enabled ? adminApi.pauseSchedule(row.id) : adminApi.resumeSchedule(row.id))
                          .then(() => {
                            message.success(row.enabled ? t("jobs.paused") : t("jobs.resumed"));
                            void resource.reload();
                          })
                          .catch((error: Error) => message.error(error.message))
                      }
                    >
                      {row.enabled ? t("jobs.pause") : t("jobs.resume")}
                    </Button>
                    <Button size="small" type="link" icon={<EditOutlined />} onClick={() => openSchedule(row)}>
                      {t("common.edit")}
                    </Button>
                    <Button
                      size="small"
                      type="link"
                      danger
                      icon={<DeleteOutlined />}
                      onClick={() =>
                        modal.confirm({
                          title: t("common.confirmDelete"),
                          okText: t("common.delete"),
                          okButtonProps: { danger: true },
                          onOk: () =>
                            adminApi
                              .deleteSchedule(row.id)
                              .then(() => {
                                message.success(t("common.deleted"));
                                void resource.reload();
                              })
                              .catch((error: Error) => message.error(error.message)),
                        })
                      }
                    >
                      {t("common.delete")}
                    </Button>
                  </Space>
                ),
              },
            ]}
          />
        </Card>
      ),
    },
    {
      key: "definitions",
      label: t("jobs.registered"),
      children: (
        <Card variant="borderless" className="fa-card">
          <Table
            rowKey="name"
            dataSource={snapshot.definitions}
            pagination={false}
            columns={[
              { title: t("common.name"), dataIndex: "name" },
              { title: t("jobs.permission"), dataIndex: "permission", render: (value?: string) => value ?? "-" },
              { title: t("jobs.maxAttempts"), dataIndex: "max_attempts", width: 140 },
              {
                title: t("jobs.retryable"),
                dataIndex: "retryable",
                width: 120,
                render: (value: boolean) =>
                  value ? <Tag color="success">{t("common.yes")}</Tag> : <Tag>{t("common.no")}</Tag>,
              },
            ]}
          />
        </Card>
      ),
    },
    {
      key: "recent",
      label: t("jobs.recent"),
      children: (
        <Card variant="borderless" className="fa-card">
          <Table<JobEnvelope>
            rowKey={(row) => String(row.id ?? JSON.stringify(row))}
            dataSource={snapshot.recent}
            pagination={{ pageSize: 10 }}
            columns={[
              { title: "ID", dataIndex: "id", ellipsis: true },
              { title: t("jobs.job"), dataIndex: "name" },
              { title: t("jobs.attempt"), dataIndex: "attempt", width: 120 },
            ]}
          />
        </Card>
      ),
    },
    {
      key: "runs",
      label: t("jobs.runs"),
      children: <JobRunsPanel />,
    },
    {
      key: "dead",
      label: t("jobs.deadLetters"),
      children: (
        <Card variant="borderless" className="fa-card">
          <Table
            rowKey={(row) => String(row.envelope?.id ?? JSON.stringify(row))}
            dataSource={snapshot.dead_letters}
            pagination={false}
            locale={{
              emptyText: (
                <AdminState
                  title={t("jobs.deadEmpty")}
                  description={t("jobs.deadEmptyBody")}
                />
              ),
            }}
            columns={[
              { title: "ID", render: (_, row) => row.envelope?.id ?? "-" },
              { title: t("jobs.job"), render: (_, row) => row.envelope?.name ?? "-" },
              { title: t("common.message"), render: (_, row) => row.message ?? "-" },
              {
                title: t("common.operations"),
                width: 220,
                render: (_, row) => {
                  const id = row.envelope?.id;
                  if (!id) return null;
                  return (
                    <Space>
                      <Button
                        size="small"
                        type="link"
                        icon={<RocketOutlined />}
                        onClick={() =>
                          adminApi
                            .requeueDead(id)
                            .then(() => {
                              message.success(t("jobs.requeued"));
                              void resource.reload();
                            })
                            .catch((error: Error) => message.error(error.message))
                        }
                      >
                        {t("jobs.requeue")}
                      </Button>
                      <Button
                        size="small"
                        type="link"
                        danger
                        icon={<DeleteOutlined />}
                        onClick={() =>
                          modal.confirm({
                            title: t("jobs.discardConfirm"),
                            okText: t("jobs.discard"),
                            okButtonProps: { danger: true },
                            onOk: () =>
                              adminApi
                                .discardDead(id)
                                .then(() => {
                                  message.success(t("jobs.discarded"));
                                  void resource.reload();
                                })
                                .catch((error: Error) => message.error(error.message)),
                          })
                        }
                      >
                        {t("jobs.discard")}
                      </Button>
                    </Space>
                  );
                },
              },
            ]}
          />
        </Card>
      ),
    },
  ];

  const backlog = snapshot.backlog ?? { pending: 0, running: 0, retrying: 0, failed: 0 };
  const failures = snapshot.scheduler_failures ?? [];

  return (
    <AdminPage
      title={t("jobs.title")}
      extra={
        <Space wrap>
          <Button icon={<ReloadOutlined />} loading={resource.loading} onClick={() => void resource.reload()}>
            {t("common.refresh")}
          </Button>
          {allowEnqueue ? (
            <Button
              onClick={() =>
                adminApi
                  .purgeDeadLetters()
                  .then((res) => {
                    message.success(t("jobs.purged", { count: res.purged }));
                    void resource.reload();
                  })
                  .catch((error: Error) => message.error(error.message))
              }
            >
              {t("jobs.purgeDead")}
            </Button>
          ) : null}
          {allowEnqueue ? (
            <Button type="primary" icon={<RocketOutlined />} onClick={() => setEnqueueOpen(true)}>
              {t("jobs.enqueue")}
            </Button>
          ) : null}
        </Space>
      }
    >
      <>
      <Space wrap style={{ marginBottom: 16 }}>
        <Tag>
          {t("jobs.backlog")}: {t("jobs.pending")} {backlog.pending}
        </Tag>
        <Tag color="processing">
          {t("jobs.running")} {backlog.running}
        </Tag>
        <Tag color="warning">
          {t("jobs.retrying")} {backlog.retrying}
        </Tag>
        <Tag color="error">
          {t("jobs.failed")} {backlog.failed}
        </Tag>
      </Space>
      {failures.length > 0 ? (
        <Card size="small" className="fa-card" style={{ marginBottom: 16 }} title={t("jobs.schedulerFailures")}>
          <Table
            size="small"
            pagination={false}
            rowKey={(row) => `${row.schedule_id}:${row.at_unix}:${row.message}`}
            dataSource={failures.slice(0, 10)}
            columns={[
              { title: "ID", dataIndex: "schedule_id", ellipsis: true },
              { title: t("common.message"), dataIndex: "message", ellipsis: true },
              {
                title: t("common.time"),
                dataIndex: "at_unix",
                width: 180,
                render: (value: number) => formatNextRun(value),
              },
            ]}
          />
        </Card>
      ) : null}
      <Tabs items={tabs} />
      </>

      <Modal
        title={t("jobs.enqueueTitle")}
        open={enqueueOpen}
        onCancel={() => setEnqueueOpen(false)}
        onOk={() => void enqueue()}
        okText={t("jobs.enqueue")}
        cancelText={t("common.cancel")}
      >
        <Form form={enqueueForm} layout="vertical" requiredMark="optional">
          <Form.Item name="name" label={t("jobs.job")} rules={[{ required: true }]}>
            <Select options={jobOptions} placeholder={t("jobs.selectJob")} />
          </Form.Item>
          <Form.Item name="payload" label={t("jobs.payload")}>
            <Input.TextArea rows={4} placeholder="{}" />
          </Form.Item>
        </Form>
      </Modal>

      <Modal
        title={editing ? t("jobs.scheduleTitleEdit") : t("jobs.scheduleTitleNew")}
        open={scheduleOpen}
        onCancel={() => setScheduleOpen(false)}
        onOk={() => void saveSchedule()}
        okText={t("common.save")}
        cancelText={t("common.cancel")}
      >
        <Form form={scheduleForm} layout="vertical" requiredMark="optional">
          <Form.Item name="job" label={t("jobs.job")} rules={[{ required: true }]}>
            <Select options={jobOptions} placeholder={t("jobs.selectJob")} />
          </Form.Item>
          <Form.Item name="cron" label={t("jobs.cronLabel")} rules={[{ required: true }]}>
            <Input placeholder="*/5 * * * *" />
          </Form.Item>
          <Form.Item
            name="timezone"
            label={t("jobs.timezone")}
            rules={[{ required: true }]}
            extra={t("jobs.timezoneHint")}
          >
            <Input placeholder="UTC" />
          </Form.Item>
          <Form.Item name="payload" label={t("jobs.payload")}>
            <Input.TextArea rows={3} placeholder="{}" />
          </Form.Item>
          <Form.Item name="enabled" label={t("jobs.enabled")} valuePropName="checked">
            <Switch />
          </Form.Item>
        </Form>
      </Modal>
    </AdminPage>
  );
}