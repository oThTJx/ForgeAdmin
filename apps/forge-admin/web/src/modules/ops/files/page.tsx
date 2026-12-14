import { DeleteOutlined, DownloadOutlined, InboxOutlined, ReloadOutlined, UploadOutlined } from "@ant-design/icons";
import { downloadBlob } from "@/core/platform/browser";
import { formatBytes, formatDateTime } from "@/core/platform/format";
import { type FileRow } from "@/core/platform/types";
import { hasPermission } from "@/core/resources/resource-registry";
import { useIdentity } from "@/core/auth/identity";
import { adminQueryKeys } from "@/core/query/keys";
import { USER_SELECT_EDITOR } from "@/core/crud/presets";
import { useAsyncLabels } from "@/core/crud/use-async-labels";
import {
  acceptedExtensions,
  formatForFilename,
  formatMiBLabel,
  formatsAllowedByPolicy,
  validateCandidateFile,
} from "@/modules/infra/storage/model";
import type { StorageCapabilities } from "@/modules/infra/storage/types";
import {
  formatApiError,
  formatUploadFailureMessage,
  sha256Hex,
  uploadWithProgress,
  type UploadFailure,
} from "@/modules/infra/storage/upload";
import { resolveUploadTarget } from "@/modules/infra/integrations/model";
import {
  App,
  Button,
  Input,
  Modal,
  Progress,
  Space,
  Table,
  Tag,
  Typography,
  Upload,
} from "antd";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/ui/AdminPage";
import { AdminState } from "@/ui/AdminState";
import { adminApi, client } from "@/runtime/forge-client";
import { ListSurfacePending } from "@/ui/list-surface";
import { tableLoading } from "@/runtime/table-loading";
import { useAsyncResource } from "@/runtime/use-async-resource";

function emptyCapabilities(): StorageCapabilities {
  return {
    upload_mode: "api_proxy",
    quota_bytes_per_owner: 0,
    default_policy: {
      policy_key: "default",
      boundary_revision: 0,
      policy_revision: 0,
      max_file_bytes: 0,
      allowed_formats: [],
      max_image_width: 0,
      max_image_height: 0,
      max_image_pixels: 0,
      quota_bytes_per_owner: 0,
      upload_intent_ttl_secs: 0,
    },
    format_catalog: [],
  };
}

export default function FilesPage() {
  const { t, i18n } = useTranslation();
  const { message, modal } = App.useApp();
  const { data: identity } = useIdentity();
  const permissions = identity?.permissions ?? [];
  const allowUpload = hasPermission(permissions, "storage", "upload");
  const allowDelete = hasPermission(permissions, "storage", "delete");
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const [query, setQuery] = useState("");
  const [uploadOpen, setUploadOpen] = useState(false);
  const [file, setFile] = useState<File | null>(null);
  const [uploading, setUploading] = useState(false);
  const [progress, setProgress] = useState<number | null>(null);
  const abortRef = useRef<(() => void) | null>(null);
  const cancelledRef = useRef(false);
  const uploadingRef = useRef(false);

  useEffect(() => {
    return () => {
      abortRef.current?.();
      abortRef.current = null;
    };
  }, []);

  const resource = useAsyncResource(
    adminQueryKeys.storage.files(page, pageSize, query),
    useCallback(
      () => adminApi.files({ page, pageSize, q: query || undefined }),
      [page, pageSize, query],
    ),
    {
      data: [] as FileRow[],
      total: 0,
      usage_bytes: 0,
      quota_bytes: 0,
    },
    { onError: (text) => message.error(text) },
  );
  const capabilities = useAsyncResource(
    adminQueryKeys.storage.capabilities(),
    useCallback(async () => adminApi.fileCapabilities(), []),
    emptyCapabilities(),
  );

  const rows = resource.data.data ?? [];
  const uploaderLabels = useAsyncLabels(
    USER_SELECT_EDITOR,
    rows
      .map((row) => row.uploaded_by)
      .filter((value): value is string => Boolean(value)),
  );
  const total = resource.data.total ?? 0;
  const hasRows = rows.length > 0;
  const usageBytes = resource.data.usage_bytes ?? 0;
  const quotaBytes = resource.data.quota_bytes ?? 0;
  const capsReady =
    !capabilities.initialLoading &&
    !capabilities.error &&
    capabilities.data.format_catalog.length > 0 &&
    capabilities.data.default_policy.max_file_bytes > 0;
  const policy = capabilities.data.default_policy;
  const catalog = capabilities.data.format_catalog;
  const allowedFormats = useMemo(
    () => formatsAllowedByPolicy(catalog, policy.allowed_formats.map(String)),
    [catalog, policy.allowed_formats],
  );
  const accept = useMemo(
    () => (capsReady ? acceptedExtensions(allowedFormats).join(",") : undefined),
    [allowedFormats, capsReady],
  );
  const formatLabels = useMemo(() => {
    const locale = i18n.language === "zh-CN" ? "zh-CN" : "en-US";
    return allowedFormats.map((format) => format.name[locale] ?? format.id).join(", ");
  }, [allowedFormats, i18n.language]);
  const showFormatColumn = rows.some((row) => row.format);
  const showDimensionsColumn = rows.some(
    (row) => row.image_width != null && row.image_height != null,
  );

  const translateValidation = (reason: "format" | "size" | null): string | null => {
    if (!reason) return null;
    return reason === "format"
      ? t("files.unsupportedFormat")
      : t("files.fileTooLarge");
  };

  const upload = async () => {
    if (uploading || !file || !capsReady) return;
    const invalid = translateValidation(validateCandidateFile(file, policy, catalog));
    if (invalid) {
      message.error(invalid);
      return;
    }
    const format = formatForFilename(catalog, file.name);
    if (!format) {
      message.error(t("files.unsupportedFormat"));
      return;
    }
    setUploading(true);
    uploadingRef.current = true;
    cancelledRef.current = false;
    setProgress(0);
    let delivery = "api_proxy";
    try {
      const expected_sha256 = await sha256Hex(file);
      if (cancelledRef.current) {
        message.info(t("files.uploadCancelled"));
        return;
      }
      const intent = await adminApi.createUploadUrl({
        filename: file.name,
        content_type: format.content_type,
        expected_size: file.size,
        ...(expected_sha256 ? { expected_sha256 } : {}),
      });
      if (cancelledRef.current) {
        message.info(t("files.uploadCancelled"));
        return;
      }
      delivery = intent.delivery;
      const target = resolveUploadTarget(client.baseUrl, intent);
      const headers = { ...target.headers };
      if (
        !Object.keys(headers).some((key) => key.toLowerCase() === "content-type")
      ) {
        headers["content-type"] = format.content_type;
      }
      const { promise, abort } = uploadWithProgress(
        { ...target, headers },
        file,
        (ratio) => setProgress(ratio),
      );
      abortRef.current = abort;
      await promise;
      if (cancelledRef.current) {
        message.info(t("files.uploadCancelled"));
        return;
      }
      await adminApi.completeUpload(intent.intent_id);
      message.success(t("common.uploaded"));
      setUploadOpen(false);
      setFile(null);
      await resource.reload();
    } catch (error) {
      const failure = error as UploadFailure;
      if (
        typeof failure?.status === "number" &&
        typeof failure?.aborted === "boolean"
      ) {
        message.error(formatUploadFailureMessage(delivery, failure, t));
      } else {
        message.error(formatApiError(error, t));
      }
    } finally {
      uploadingRef.current = false;
      cancelledRef.current = false;
      abortRef.current = null;
      setUploading(false);
      setProgress(null);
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
          <Button
            icon={<ReloadOutlined />}
            loading={resource.loading || capabilities.loading}
            onClick={() => {
              void resource.reload();
              void capabilities.reload();
            }}
          >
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
            <Button
              type="primary"
              icon={<UploadOutlined />}
              disabled={!capsReady}
              onClick={() => setUploadOpen(true)}
            >
              {t("common.upload")}
            </Button>
          ) : null}
        </Space>
      }
    >
      {capabilities.error ? (
        <AdminState
          tone="error"
          title={t("files.capabilitiesFailed")}
          description={capabilities.error}
          action={<Button onClick={() => void capabilities.reload()}>{t("common.retry")}</Button>}
        />
      ) : null}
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
      </Space>
      <div className="fa-card fa-table-card">
        <Table<FileRow>
          className="fa-protable"
          rowKey="id"
          loading={tableLoading(
            resource.loading,
            resource.initialLoading && !hasRows,
          )}
          dataSource={rows}
          scroll={{ x: "max-content" }}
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
            emptyText:
              resource.initialLoading && !hasRows ? (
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
                  title={t("states.noFilesTitle")}
                  description={t("states.noFilesBody")}
                />
              ),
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
            ...(showFormatColumn
              ? [
                  {
                    title: t("files.format"),
                    dataIndex: "format",
                    width: 120,
                    render: (value?: string | null) => value || "-",
                  },
                ]
              : []),
            ...(showDimensionsColumn
              ? [
                  {
                    title: t("files.dimensions"),
                    key: "dimensions",
                    width: 140,
                    render: (_: unknown, row: FileRow) =>
                      row.image_width != null && row.image_height != null
                        ? `${row.image_width}×${row.image_height}`
                        : "-",
                  },
                ]
              : []),
            {
              title: t("files.uploader"),
              dataIndex: "uploaded_by",
              width: 180,
              ellipsis: true,
              render: (value?: string | null) =>
                value ? uploaderLabels.get(value) ?? value : "-",
            },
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
        okButtonProps={{
          disabled: !file || !capsReady || uploading,
          loading: uploading,
        }}
        onOk={() => void upload()}
        onCancel={() => {
          if (uploadingRef.current) {
            cancelledRef.current = true;
            abortRef.current?.();
            return;
          }
          setUploadOpen(false);
          setFile(null);
          setProgress(null);
        }}
        okText={t("common.upload")}
        cancelText={uploading ? t("files.cancelUpload") : t("common.cancel")}
      >
        <Upload.Dragger
          accept={accept}
          maxCount={1}
          disabled={uploading}
          beforeUpload={(next) => {
            if (!capsReady) {
              message.error(t("files.uploadHintUnavailable"));
              return Upload.LIST_IGNORE;
            }
            const invalid = translateValidation(validateCandidateFile(next, policy, catalog));
            if (invalid) {
              message.error(invalid);
              setFile(null);
              return Upload.LIST_IGNORE;
            }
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
          <p className="ant-upload-hint">
            {capsReady
              ? t("files.uploadHint", {
                  size: formatMiBLabel(policy.max_file_bytes),
                  formats: formatLabels || "-",
                })
              : t("files.uploadHintUnavailable")}
          </p>
        </Upload.Dragger>
        {capsReady ? (
          <Typography.Paragraph type="secondary" style={{ marginTop: 12 }}>
            {capabilities.data.upload_mode === "direct"
              ? t("files.uploadModeDirect")
              : t("files.uploadModeProxy")}
          </Typography.Paragraph>
        ) : null}
        {progress != null ? (
          <div style={{ marginTop: 16 }}>
            <Progress percent={Math.round(progress * 100)} status={uploading ? "active" : undefined} />
            <Typography.Text type="secondary">
              {t("files.uploadProgress", { percent: Math.round(progress * 100) })}
            </Typography.Text>
          </div>
        ) : null}
      </Modal>
    </AdminPage>
  );
}
