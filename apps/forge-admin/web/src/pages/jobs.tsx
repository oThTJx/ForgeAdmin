import {
  Button,
  Form,
  Input,
  Modal,
  Popconfirm,
  Select,
  Space,
  Switch,
  Table,
  Tag,
  message,
} from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";

type JobDefinition = {
  name: string;
  permission?: string | null;
  max_attempts: number;
  retryable: boolean;
};

type ScheduleView = {
  id: string;
  job: string;
  cron: string;
  payload?: unknown;
  enabled: boolean;
};

export function JobsPage() {
  const { t } = useTranslation();
  const [recent, setRecent] = useState<Record<string, unknown>[]>([]);
  const [dead, setDead] = useState<Record<string, unknown>[]>([]);
  const [defs, setDefs] = useState<JobDefinition[]>([]);
  const [schedules, setSchedules] = useState<ScheduleView[]>([]);
  const [open, setOpen] = useState(false);
  const [form] = Form.useForm();

  const [schedOpen, setSchedOpen] = useState(false);
  const [editing, setEditing] = useState<ScheduleView | null>(null);
  const [sform] = Form.useForm();

  const load = useCallback(async () => {
    try {
      const body = await api<{
        data: {
          definitions: JobDefinition[];
          schedules: ScheduleView[];
          recent: Record<string, unknown>[];
          dead_letters: unknown[];
        };
      }>("/admin/jobs");
      setDefs(body.data?.definitions ?? []);
      setSchedules(body.data?.schedules ?? []);
      setRecent(body.data?.recent ?? []);
      setDead((body.data?.dead_letters as Record<string, unknown>[]) ?? []);
    } catch (e) {
      message.error((e as Error).message);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const enqueue = async () => {
    const values = await form.validateFields();
    let payload = {};
    try {
      payload = values.payload ? JSON.parse(values.payload) : {};
    } catch {
      message.error(t("jobs.payloadInvalid"));
      return;
    }
    try {
      await api("/admin/jobs", {
        method: "POST",
        body: JSON.stringify({ name: values.name, payload }),
      });
      message.success(t("jobs.enqueued"));
      setOpen(false);
      await load();
    } catch (e) {
      message.error((e as Error).message);
    }
  };

  const openSchedule = (row?: ScheduleView) => {
    setEditing(row ?? null);
    sform.setFieldsValue(
      row
        ? {
            job: row.job,
            cron: row.cron,
            payload: JSON.stringify(row.payload ?? {}),
            enabled: row.enabled,
          }
        : { cron: "* * * * *", payload: "{}", enabled: true },
    );
    setSchedOpen(true);
  };

  const saveSchedule = async () => {
    const values = await sform.validateFields();
    let payload = {};
    try {
      payload = values.payload ? JSON.parse(values.payload) : {};
    } catch {
      message.error(t("jobs.payloadInvalid"));
      return;
    }
    const body = {
      job: values.job,
      cron: values.cron,
      payload,
      enabled: Boolean(values.enabled),
    };
    try {
      if (editing) {
        await api(`/admin/job-schedules/${editing.id}`, {
          method: "PUT",
          body: JSON.stringify(body),
        });
      } else {
        await api("/admin/job-schedules", {
          method: "POST",
          body: JSON.stringify(body),
        });
      }
      message.success(t("common.saved"));
      setSchedOpen(false);
      await load();
    } catch (e) {
      message.error((e as Error).message);
    }
  };

  const deleteSchedule = async (id: string) => {
    try {
      await api(`/admin/job-schedules/${id}`, { method: "DELETE" });
      message.success(t("common.deleted"));
      await load();
    } catch (e) {
      message.error((e as Error).message);
    }
  };

  return (
    <div>
      <Space style={{ marginBottom: 16 }}>
        <h2 style={{ margin: 0 }}>{t("jobs.title")}</h2>
        <Button type="primary" onClick={() => setOpen(true)}>
          {t("jobs.enqueue")}
        </Button>
        <Button onClick={() => void load()}>{t("common.refresh")}</Button>
      </Space>

      <Space style={{ marginBottom: 8 }}>
        <h3 style={{ margin: 0 }}>{t("jobs.schedules")}</h3>
        <Button size="small" onClick={() => openSchedule()}>
          {t("jobs.newSchedule")}
        </Button>
      </Space>
      <Table
        rowKey="id"
        dataSource={schedules}
        pagination={false}
        style={{ marginBottom: 24 }}
        columns={[
          { title: "ID", dataIndex: "id" },
          { title: t("jobs.job"), dataIndex: "job" },
          { title: t("jobs.cron"), dataIndex: "cron" },
          {
            title: t("jobs.enabled"),
            dataIndex: "enabled",
            render: (v: boolean) =>
              v ? (
                <Tag color="green">{t("common.enabled")}</Tag>
              ) : (
                <Tag>{t("common.disabled")}</Tag>
              ),
          },
          {
            title: t("jobs.payload"),
            render: (_, r) => JSON.stringify(r.payload ?? {}),
          },
          {
            title: t("common.operations"),
            render: (_, row) => (
              <Space>
                <a onClick={() => openSchedule(row)}>{t("common.edit")}</a>
                <Popconfirm
                  title={t("common.confirmDelete")}
                  onConfirm={() => void deleteSchedule(row.id)}
                >
                  <a style={{ color: "#cf1322" }}>{t("common.delete")}</a>
                </Popconfirm>
              </Space>
            ),
          },
        ]}
      />

      <h3>{t("jobs.registered")}</h3>
      <Table
        rowKey="name"
        dataSource={defs}
        pagination={false}
        style={{ marginBottom: 24 }}
        columns={[
          { title: t("common.name"), dataIndex: "name" },
          { title: t("jobs.permission"), dataIndex: "permission" },
          { title: t("jobs.maxAttempts"), dataIndex: "max_attempts" },
          {
            title: t("jobs.retryable"),
            dataIndex: "retryable",
            render: (v: boolean) => (v ? t("common.yes") : t("common.no")),
          },
        ]}
      />
      <h3>{t("jobs.recent")}</h3>
      <Table
        rowKey={(r) => String(r.id ?? JSON.stringify(r))}
        dataSource={recent}
        columns={[
          { title: "ID", dataIndex: "id" },
          { title: t("common.name"), dataIndex: "name" },
          { title: t("jobs.attempt"), dataIndex: "attempt" },
        ]}
        pagination={false}
        style={{ marginBottom: 24 }}
      />
      <h3>{t("jobs.deadLetters")}</h3>
      <Table
        rowKey={(r) =>
          String((r.envelope as { id?: string } | undefined)?.id ?? JSON.stringify(r))
        }
        dataSource={dead}
        columns={[
          {
            title: "ID",
            render: (_, r) =>
              String((r.envelope as { id?: string } | undefined)?.id ?? ""),
          },
          {
            title: t("jobs.job"),
            render: (_, r) =>
              String((r.envelope as { name?: string } | undefined)?.name ?? ""),
          },
          { title: t("common.message"), dataIndex: "message" },
          {
            title: t("common.operations"),
            render: (_, r) => {
              const id = (r.envelope as { id?: string } | undefined)?.id;
              if (!id) return null;
              return (
                <Space>
                  <a
                    onClick={() => {
                      void (async () => {
                        try {
                          await api(`/admin/jobs/dead/${encodeURIComponent(id)}/requeue`, {
                            method: "POST",
                          });
                          message.success(t("jobs.requeued"));
                          await load();
                        } catch (e) {
                          message.error((e as Error).message);
                        }
                      })();
                    }}
                  >
                    {t("jobs.requeue")}
                  </a>
                  <Popconfirm
                    title={t("jobs.discardConfirm")}
                    onConfirm={() => {
                      void (async () => {
                        try {
                          await api(`/admin/jobs/dead/${encodeURIComponent(id)}`, {
                            method: "DELETE",
                          });
                          message.success(t("jobs.discarded"));
                          await load();
                        } catch (e) {
                          message.error((e as Error).message);
                        }
                      })();
                    }}
                  >
                    <a style={{ color: "#cf1322" }}>{t("jobs.discard")}</a>
                  </Popconfirm>
                </Space>
              );
            },
          },
        ]}
        pagination={false}
      />

      <Modal
        title={t("jobs.enqueueTitle")}
        open={open}
        onOk={() => void enqueue()}
        onCancel={() => setOpen(false)}
      >
        <Form form={form} layout="vertical">
          <Form.Item name="name" label={t("jobs.job")} rules={[{ required: true }]}>
            <Select
              placeholder={t("jobs.selectJob")}
              options={defs.map((d) => ({ label: d.name, value: d.name }))}
            />
          </Form.Item>
          <Form.Item name="payload" label="Payload JSON">
            <Input.TextArea rows={4} placeholder="{}" />
          </Form.Item>
        </Form>
      </Modal>

      <Modal
        title={editing ? t("jobs.scheduleTitleEdit") : t("jobs.scheduleTitleNew")}
        open={schedOpen}
        onOk={() => void saveSchedule()}
        onCancel={() => setSchedOpen(false)}
      >
        <Form form={sform} layout="vertical">
          <Form.Item name="job" label={t("jobs.job")} rules={[{ required: true }]}>
            <Select
              placeholder={t("jobs.selectJob")}
              options={defs.map((d) => ({ label: d.name, value: d.name }))}
            />
          </Form.Item>
          <Form.Item
            name="cron"
            label={t("jobs.cronLabel")}
            rules={[{ required: true }]}
          >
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
    </div>
  );
}
