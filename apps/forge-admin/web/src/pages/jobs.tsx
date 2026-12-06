import {
  DeleteOutlined,
  EditOutlined,
  PlusOutlined,
  ReloadOutlined,
  RocketOutlined,
} from "@ant-design/icons";
import type { JobSchedule, JobsSnapshot, JobEnvelope } from "@/admin";
import { AdminPage } from "../components/AdminPage";
import { AdminState } from "../components/AdminState";
import {
  App,
  Button,
  Card,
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
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { adminApi } from "../forge-client";

type EnqueueForm = { name: string; payload?: string };
type ScheduleForm = { job: string; cron: string; payload?: string; enabled?: boolean };

export function JobsPage() {
  const { t } = useTranslation();
  const { message, modal } = App.useApp();
  const [snapshot, setSnapshot] = useState<JobsSnapshot>({
    definitions: [],
    schedules: [],
    recent: [],
    dead_letters: [],
  });
  const [loading, setLoading] = useState(false);
  const [enqueueOpen, setEnqueueOpen] = useState(false);
  const [scheduleOpen, setScheduleOpen] = useState(false);
  const [editing, setEditing] = useState<JobSchedule | null>(null);
  const [enqueueForm] = Form.useForm<EnqueueForm>();
  const [scheduleForm] = Form.useForm<ScheduleForm>();

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const body = await adminApi.jobs();
      setSnapshot(body.data);
    } catch (error) {
      message.error((error as Error).message);
    } finally {
      setLoading(false);
    }
  }, [message]);

  useEffect(() => {
    void load();
  }, [load]);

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
      await load();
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
            payload: JSON.stringify(row.payload ?? {}),
            enabled: row.enabled,
          }
        : { job: undefined, cron: "* * * * *", payload: "{}", enabled: true },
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
      payload,
      enabled: Boolean(values.enabled),
    };
    try {
      if (editing) await adminApi.updateSchedule(editing.id, body);
      else await adminApi.createSchedule(body);
      message.success(t("common.saved"));
      setScheduleOpen(false);
      await load();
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
            <Button type="primary" size="small" icon={<PlusOutlined />} onClick={() => openSchedule()}>
              {t("jobs.newSchedule")}
            </Button>
          }
        >
          <Table<JobSchedule>
            rowKey="id"
            loading={loading}
            dataSource={snapshot.schedules}
            pagination={false}
            locale={{
              emptyText: (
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
                width: 160,
                render: (_, row) => (
                  <Space>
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
                          okButtonProps: { danger: true },
                          onOk: () =>
                            adminApi
                              .deleteSchedule(row.id)
                              .then(() => {
                                message.success(t("common.deleted"));
                                void load();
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
                              void load();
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
                            okButtonProps: { danger: true },
                            onOk: () =>
                              adminApi
                                .discardDead(id)
                                .then(() => {
                                  message.success(t("jobs.discarded"));
                                  void load();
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

  return (
    <AdminPage
      title={t("jobs.title")}
      extra={
        <Space wrap>
          <Button icon={<ReloadOutlined />} loading={loading} onClick={() => void load()}>
            {t("common.refresh")}
          </Button>
          <Button type="primary" icon={<RocketOutlined />} onClick={() => setEnqueueOpen(true)}>
            {t("jobs.enqueue")}
          </Button>
        </Space>
      }
    >
      <Tabs items={tabs} />

      <Modal
        title={t("jobs.enqueueTitle")}
        open={enqueueOpen}
        onCancel={() => setEnqueueOpen(false)}
        onOk={() => void enqueue()}
        okText={t("jobs.enqueue")}
      >
        <Form form={enqueueForm} layout="vertical">
          <Form.Item name="name" label={t("jobs.job")} rules={[{ required: true }]}>
            <Select options={jobOptions} placeholder={t("jobs.selectJob")} />
          </Form.Item>
          <Form.Item name="payload" label="Payload JSON">
            <Input.TextArea rows={4} placeholder="{}" />
          </Form.Item>
        </Form>
      </Modal>

      <Modal
        title={editing ? t("jobs.scheduleTitleEdit") : t("jobs.scheduleTitleNew")}
        open={scheduleOpen}
        onCancel={() => setScheduleOpen(false)}
        onOk={() => void saveSchedule()}
      >
        <Form form={scheduleForm} layout="vertical">
          <Form.Item name="job" label={t("jobs.job")} rules={[{ required: true }]}>
            <Select options={jobOptions} placeholder={t("jobs.selectJob")} />
          </Form.Item>
          <Form.Item name="cron" label={t("jobs.cronLabel")} rules={[{ required: true }]}>
            <Input placeholder="*/5 * * * *" />
          </Form.Item>
          <Form.Item name="payload" label="Payload JSON">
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
