import { DeleteOutlined, DownloadOutlined, InboxOutlined, ReloadOutlined, UploadOutlined } from "@ant-design/icons";
import {
  downloadBlob,
  fileToBase64,
  formatBytes,
  formatDateTime,
  hasPermission,
  type FileRow,
} from "@/admin";
import {
  App,
  Button,
  Input,
  Modal,
  Space,
  Table,
  Tag,
  Typography,
  Upload,
} from "antd";
import { useGetIdentity } from "@refinedev/core";
import { useCallback, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "../components/AdminPage";
import { AdminState } from "../components/AdminState";
import { adminApi } from "../forge-client";
import {
  listSurfaceBodyScrollY,
  listSurfaceEmptyText,
  listSurfaceSlotStyle,
} from "../shell/list-surface";
import { tableLoading } from "../shell/table-loading";
import { useAsyncResource } from "../shell/use-async-resource";

export function FilesPage() {
  const { t, i18n } = useTranslation();
  const { message, modal } = App.useApp();
  const { data: identity } = useGetIdentity<{ permissions?: string[] }>();
  const permissions = identity?.permissions ?? [];
  const allowUpload = hasPermission(permissions, "storage", "upload");
  const allowDelete = hasPermission(permissions, "storage", "delete");
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const [query, setQuery] = useState("");
  const [uploadOpen, setUploadOpen] = useState(false);
  const [file, setFile] = useState<File | null>(null);
  const [uploading, setUploading] = useState(false);

  const resource = useAsyncResource(
    useCallback(
      () => adminApi.files({ page, page_size: pageSize, q: query || undefined }),
      [page, pageSize, query],
    ),
    {
      data: [] as FileRow[],
      total: 0,
      usage_bytes: 0,
      quota_bytes: 0,
      direct_upload: false,
    },
    { onError: (text) => message.error(text) },
  );
  const rows = resource.data.data ?? [];
  const total = resource.data.total ?? 0;
  const hasRows = rows.length > 0;
  const usageBytes = resource.data.usage_bytes ?? 0;
  const quotaBytes = resource.data.quota_bytes ?? 0;
  const directUpload = Boolean(resource.data.direct_upload);

  const upload = async () => {
    if (!file) return;
    setUploading(true);
    try {
      if (directUpload) {
        const intent = await adminApi.createUploadUrl({
          filename: file.name,
          content_type: file.type || "application/octet-stream",
          expected_size: file.size,
        });
        const headers = new Headers(intent.headers ?? {});
        if (!headers.has("content-type")) {
          headers.set("content-type", file.type || "application/octet-stream");
        }
        const put = await fetch(intent.url, { method: "PUT", headers, body: file });
        if (!put.ok) {
          throw new Error(`direct upload failed (${put.status})`);
        }
        await adminApi.completeUpload(intent.intent_id);
      } else {
        const content = await fileToBase64(file);
        await adminApi.uploadFile(file.name, content);
      }
      message.success(t("common.uploaded"));
      setUploadOpen(false);
      setFile(null);
      await resource.reload();
    } catch (error) {
      message.error((error as Error).message);
    } finally {
      setUploading(false);
    }
  };

  const download = async (row: FileRow) => {
    try {
      downloadBlob(await adminApi.downloadFile(row.id), row.name);
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  const remove = (row: FileRow) =>
    modal.confirm({
      title: t("common.confirmDelete"),
      okText: t("common.delete"),
      okButtonProps: { danger: true },
      onOk: () =>
        adminApi
          .deleteFile(row.id)
          .then(() => {
            message.success(t("common.deleted"));
            void resource.reload();
          })
          .catch((error: Error) => message.error(error.message)),
    });

  return (
    <AdminPage
      title={t("files.title")}
      subtitle={t("files.subtitle")}
      extra={
        <Space wrap>
          <Button icon={<ReloadOutlined />} loading={resource.loading} onClick={() => void resource.reload()}>
            {t("common.refresh")}
          </Button>
          {allowDelete ? (
            <Button
              onClick={() =>
                adminApi
                  .reaperFiles()
                  .then((res) => {
                    message.success(t("files.reaperDone", { count: res.purged }));
                    void resource.reload();
                  })
                  .catch((error: Error) => message.error(error.message))
              }
            >
              {t("files.reaper")}
            </Button>
          ) : null}
          {allowUpload ? (
            <Button type="primary" icon={<UploadOutlined />} onClick={() => setUploadOpen(true)}>
              {t("common.upload")}
            </Button>
          ) : null}
        </Space>
      }
    >
      <Space wrap style={{ marginBottom: 12 }}>
        <Input.Search
          allowClear
          placeholder={t("common.searchPlaceholder")}
          onSearch={(value) => {
            setPage(1);
            setQuery(value.trim());
          }}
          style={{ width: 260 }}
        />
        <Tag>
          {t("files.usage")}: {formatBytes(usageBytes)}
          {quotaBytes > 0 ? ` / ${formatBytes(quotaBytes)}` : ""}
        </Tag>
        {directUpload ? <Tag color="processing">{t("files.directUpload")}</Tag> : null}
      </Space>
      <div className="fa-card fa-table-card">
        <Table<FileRow>
          className="fa-protable fa-table-scroll-x"
          rowKey="id"
          loading={tableLoading(resource.loading, hasRows)}
          dataSource={rows}
          style={listSurfaceSlotStyle(pageSize)}
          scroll={{ x: "max-content", y: listSurfaceBodyScrollY(pageSize) }}
          pagination={{
            current: page,
            pageSize,
            total,
            showSizeChanger: true,
            onChange: (nextPage, nextSize) => {
              setPage(nextPage);
              setPageSize(nextSize);
            },
          }}
          locale={{
            emptyText: listSurfaceEmptyText({
              pending: resource.initialLoading && !hasRows,
              rows: pageSize,
              content: resource.error ? (
                <AdminState
                  tone="error"
                  title={t("common.loadFailed")}
                  description={resource.error}
                  action={<Button onClick={() => void resource.reload()}>{t("common.retry")}</Button>}
                />
              ) : (
                <AdminState
                  title={t("states.noFilesTitle")}
                  description={t("states.noFilesBody")}
                />
              ),
            }),
          }}
          columns={[
            {
              title: t("files.fileName"),
              dataIndex: "name",
              ellipsis: true,
              render: (value: string) => <Typography.Text strong>{value}</Typography.Text>,
            },
            { title: t("files.size"), dataIndex: "size", width: 120, render: (value: number) => formatBytes(value) },
            { title: t("files.type"), dataIndex: "content_type", width: 200, ellipsis: true },
            { title: t("files.uploader"), dataIndex: "uploaded_by", width: 180, ellipsis: true },
            {
              title: t("common.time"),
              dataIndex: "created_at_unix",
              width: 190,
              render: (value?: number) => formatDateTime(value, i18n.language as "zh-CN" | "en-US"),
            },
            {
              title: t("common.operations"),
              width: 200,
              render: (_, row) => (
                <Space>
                  <Button size="small" type="link" icon={<DownloadOutlined />} onClick={() => void download(row)}>
                    {t("files.download")}
                  </Button>
                  {allowDelete ? (
                    <Button size="small" type="link" danger icon={<DeleteOutlined />} onClick={() => remove(row)}>
                      {t("common.delete")}
                    </Button>
                  ) : null}
                </Space>
              ),
            },
          ]}
        />
      </div>

      <Modal
        title={t("files.uploadTitle")}
        open={uploadOpen}
        confirmLoading={uploading}
        okButtonProps={{ disabled: !file }}
        onOk={() => void upload()}
        onCancel={() => {
          setUploadOpen(false);
          setFile(null);
        }}
        okText={t("common.upload")}
        cancelText={t("common.cancel")}
      >
        {directUpload ? (
          <Typography.Paragraph type="secondary">{t("files.directUploadHint")}</Typography.Paragraph>
        ) : null}
        <Upload.Dragger
          accept="*"
          maxCount={1}
          beforeUpload={(next) => {
            setFile(next);
            return false;
          }}
          onRemove={() => setFile(null)}
          fileList={file ? [{ uid: file.name, name: file.name, size: file.size }] : []}
        >
          <p className="ant-upload-drag-icon">
            <InboxOutlined />
          </p>
          <p className="ant-upload-text">{t("files.dropHint")}</p>
          <p className="ant-upload-hint">{t("files.uploadHint")}</p>
        </Upload.Dragger>
      </Modal>
    </AdminPage>
  );
}
