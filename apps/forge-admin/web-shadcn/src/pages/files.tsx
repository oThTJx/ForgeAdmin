import { downloadBlob, fileToBase64, formatBytes, formatDateTime, type FileRow } from "@forge/admin-core";
import { Download, FolderOpen, RefreshCw, Trash2, Upload } from "lucide-react";
import { useCallback, useEffect, useRef, useState, type DragEvent } from "react";
import { toast } from "sonner";
import { useConfirm } from "../components/confirm";
import { PageHeader } from "../components/page";
import {
  Badge,
  Button,
  Card,
  EmptyState,
  Skeleton,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../components/ui";
import { adminApi } from "../lib/api";
import { useAdmin } from "../lib/admin";
import { cn } from "../lib/utils";

export function FilesPage() {
  const { tr, locale } = useAdmin();
  const confirm = useConfirm();
  const [rows, setRows] = useState<FileRow[]>([]);
  const [loading, setLoading] = useState(true);
  const [uploading, setUploading] = useState(false);
  const [dragging, setDragging] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const body = await adminApi.files();
      setRows(body.data ?? []);
    } catch (error) {
      toast.error((error as Error).message);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const upload = async (file: File) => {
    setUploading(true);
    try {
      await adminApi.uploadFile(file.name, await fileToBase64(file));
      toast.success(tr("common.uploaded"));
      await load();
    } catch (error) {
      toast.error((error as Error).message);
    } finally {
      setUploading(false);
    }
  };

  const download = async (row: FileRow) => {
    try {
      downloadBlob(await adminApi.downloadFile(row.id), row.name);
    } catch (error) {
      toast.error((error as Error).message);
    }
  };

  const remove = async (row: FileRow) => {
    const ok = await confirm({ title: tr("common.confirmDelete"), danger: true });
    if (!ok) return;
    try {
      await adminApi.deleteFile(row.id);
      toast.success(tr("common.deleted"));
      await load();
    } catch (error) {
      toast.error((error as Error).message);
    }
  };

  const onDrop = (event: DragEvent<HTMLDivElement>) => {
    event.preventDefault();
    setDragging(false);
    const file = event.dataTransfer.files?.[0];
    if (file) void upload(file);
  };

  return (
    <div className="space-y-4">
      <PageHeader
        title={tr("files.title")}
        description={tr("files.uploadHint")}
        actions={<Button variant="outline" size="sm" onClick={() => void load()}><RefreshCw className="size-4" /> {tr("common.refresh")}</Button>}
      />
      <div
        className={cn(
          "flex cursor-pointer flex-col items-center justify-center gap-2 rounded-xl border-2 border-dashed bg-card px-6 py-10 text-center transition-colors",
          dragging ? "border-primary bg-primary/5" : "border-border hover:border-primary/50",
        )}
        onClick={() => inputRef.current?.click()}
        onDragOver={(event) => {
          event.preventDefault();
          setDragging(true);
        }}
        onDragLeave={() => setDragging(false)}
        onDrop={onDrop}
      >
        <span className="flex size-10 items-center justify-center rounded-full bg-primary/10 text-primary">
          {uploading ? <RefreshCw className="size-5 animate-spin" /> : <Upload className="size-5" />}
        </span>
        <p className="text-sm font-medium">{tr("files.dropHint")}</p>
        <p className="text-xs text-muted-foreground">{tr("files.uploadHint")}</p>
        <input
          ref={inputRef}
          type="file"
          className="hidden"
          onChange={(event) => {
            const file = event.target.files?.[0];
            event.target.value = "";
            if (file) void upload(file);
          }}
        />
      </div>
      <Card>
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>{tr("files.fileName")}</TableHead>
              <TableHead>{tr("files.size")}</TableHead>
              <TableHead>{tr("files.type")}</TableHead>
              <TableHead>{tr("files.uploader")}</TableHead>
              <TableHead>{tr("common.time")}</TableHead>
              <TableHead className="text-right">{tr("common.operations")}</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {loading ? (
              <TableRow><TableCell colSpan={6}><Skeleton className="h-6 w-full" /></TableCell></TableRow>
            ) : rows.length ? (
              rows.map((row) => (
                <TableRow key={row.id}>
                  <TableCell className="font-medium"><span className="flex items-center gap-2"><FolderOpen className="size-4 text-muted-foreground" />{row.name}</span></TableCell>
                  <TableCell>{formatBytes(row.size)}</TableCell>
                  <TableCell><Badge variant="secondary">{row.content_type ?? "-"}</Badge></TableCell>
                  <TableCell className="text-muted-foreground">{row.uploaded_by ?? "-"}</TableCell>
                  <TableCell className="text-xs text-muted-foreground">{formatDateTime(row.created_at_unix, locale)}</TableCell>
                  <TableCell className="text-right">
                    <Button variant="ghost" size="icon" className="size-7" onClick={() => void download(row)}><Download className="size-3.5" /></Button>
                    <Button variant="ghost" size="icon" className="size-7 text-destructive" onClick={() => void remove(row)}><Trash2 className="size-3.5" /></Button>
                  </TableCell>
                </TableRow>
              ))
            ) : (
              <TableRow><TableCell colSpan={6}><EmptyState title={tr("files.empty")} /></TableCell></TableRow>
            )}
          </TableBody>
        </Table>
      </Card>
    </div>
  );
}
