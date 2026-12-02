import { DeleteOutlined, DownloadOutlined, InboxOutlined, ReloadOutlined, UploadOutlined } from "@ant-design/icons";
import {
  downloadBlob,
  fileToBase64,
  formatBytes,
  formatDateTime,
  type FileRow,
} from "@forge/admin-core";
import { PageContainer } from "@ant-design/pro-components";
import {
  App,
  Button,
  Card,
  Modal,
  Space,
  Table,
  Typography,
  Upload,
} from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { adminApi } from "../forge-client";

export function FilesPage() {
  const { t, i18n } = useTranslation();
  const { message, modal } = App.useApp();
  const [rows, setRows] = useState<FileRow[]>([]);
  const [loading, setLoading] = useState(false);
  const [uploadOpen, setUploadOpen] = useState(false);
  const [file, setFile] = useState<File | null>(null);
  const [uploading, setUploading] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const body = await adminApi.files();
      setRows(body.data ?? []);
    } catch (error) {
      message.error((error as Error).message);
    } finally {
      setLoading(false);
    }
  }, [message]);

  useEffect(() => {
    void load();
  }, [load]);

  const upload = async () => {
    if (!file) return;
    setUploading(true);
    try {
      const content = await fileToBase64(file);
      await adminApi.uploadFile(file.name, content);
      message.success(t("common.uploaded"));
      setUploadOpen(false);
      setFile(null);
      await load();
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
      okButtonProps: { danger: true },
      onOk: () =>
        adminApi
          .deleteFile(row.id)
          .then(() => {
            message.success(t("common.deleted"));
            void load();
          })
          .catch((error: Error) => message.error(error.message)),
    });

  return (
    <PageContainer
      header={{
        title: t("files.title"),
        subTitle: t("files.uploadHint"),
        extra: [
          <Button key="refresh" icon={<ReloadOutlined />} loading={loading} onClick={() => void load()}>
            {t("common.refresh")}
          </Button>,
          <Button key="upload" type="primary" icon={<UploadOutlined />} onClick={() => setUploadOpen(true)}>
            {t("common.upload")}
          </Button>,
        ],
      }}
    >
      <Card variant="borderless" className="fa-card">
        <Table<FileRow>
          rowKey="id"
          loading={loading}
          dataSource={rows}
          scroll={{ x: 820 }}
          locale={{ emptyText: t("files.empty") }}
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
                  <Button size="small" type="link" danger icon={<DeleteOutlined />} onClick={() => remove(row)}>
                    {t("common.delete")}
                  </Button>
                </Space>
              ),
            },
          ]}
        />
      </Card>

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
      >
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
    </PageContainer>
  );
}
