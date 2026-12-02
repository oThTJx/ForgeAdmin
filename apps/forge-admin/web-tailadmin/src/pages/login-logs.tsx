import { formatDateTime, type LoginLogRow } from "@forge/admin-core";
import { RefreshCw, Search } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";
import { PageHeader } from "../components/page";
import {
  Badge,
  Button,
  Card,
  EmptyState,
  Input,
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

export function LoginLogsPage() {
  const { tr, locale } = useAdmin();
  const [rows, setRows] = useState<LoginLogRow[]>([]);
  const [total, setTotal] = useState(0);
  const [loading, setLoading] = useState(true);
  const [q, setQ] = useState("");
  const [applied, setApplied] = useState("");
  const [page, setPage] = useState(1);
  const pageSize = 20;

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const body = await adminApi.loginLogs({
        start: (page - 1) * pageSize,
        limit: pageSize,
        q: applied || undefined,
      });
      setRows(body.data ?? []);
      setTotal(body.total ?? 0);
    } catch (error) {
      toast.error((error as Error).message);
    } finally {
      setLoading(false);
    }
  }, [page, applied]);

  useEffect(() => {
    void load();
  }, [load]);

  return (
    <div className="space-y-4">
      <PageHeader
        title={tr("loginLogs.title")}
        actions={
          <Button variant="outline" size="sm" onClick={() => void load()}>
            <RefreshCw className="size-4" /> {tr("common.refresh")}
          </Button>
        }
      />
      <div className="flex items-center gap-2">
        <div className="relative">
          <Search className="absolute left-2.5 top-2.5 size-4 text-muted-foreground" />
          <Input
            className="w-56 pl-8"
            value={q}
            onChange={(event) => setQ(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter") {
                setApplied(q);
                setPage(1);
              }
            }}
            placeholder={tr("common.searchPlaceholder")}
          />
        </div>
        <Button
          variant="secondary"
          onClick={() => {
            setApplied(q);
            setPage(1);
          }}
        >
          {tr("common.search")}
        </Button>
      </div>
      <Card>
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>{tr("loginLogs.username")}</TableHead>
              <TableHead>{tr("loginLogs.result")}</TableHead>
              <TableHead>{tr("common.message")}</TableHead>
              <TableHead>{tr("loginLogs.entry")}</TableHead>
              <TableHead>{tr("common.time")}</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {loading ? (
              <TableRow>
                <TableCell colSpan={5}>
                  <Skeleton className="h-6 w-full" />
                </TableCell>
              </TableRow>
            ) : rows.length ? (
              rows.map((row) => (
                <TableRow key={row.id}>
                  <TableCell className="font-medium">{row.username}</TableCell>
                  <TableCell>
                    <Badge variant={row.success ? "success" : "destructive"}>
                      {row.success ? tr("loginLogs.success") : tr("loginLogs.failed")}
                    </Badge>
                  </TableCell>
                  <TableCell className="max-w-[320px] truncate text-muted-foreground">
                    {row.message ?? "-"}
                  </TableCell>
                  <TableCell>{row.entry ? <Badge variant="secondary">{row.entry}</Badge> : "-"}</TableCell>
                  <TableCell className="text-xs text-muted-foreground">
                    {formatDateTime(row.at_unix, locale)}
                  </TableCell>
                </TableRow>
              ))
            ) : (
              <TableRow>
                <TableCell colSpan={5}>
                  <EmptyState title={tr("common.noData")} />
                </TableCell>
              </TableRow>
            )}
          </TableBody>
        </Table>
        <div className="flex items-center justify-between border-t px-4 py-3 text-xs text-muted-foreground">
          <span>{tr("common.total", { total })}</span>
          <div className="flex items-center gap-2">
            <Button variant="outline" size="sm" disabled={page <= 1} onClick={() => setPage((value) => value - 1)}>
              ‹
            </Button>
            <span>
              {page} / {Math.max(1, Math.ceil(total / pageSize))}
            </span>
            <Button
              variant="outline"
              size="sm"
              disabled={page >= Math.ceil(total / pageSize)}
              onClick={() => setPage((value) => value + 1)}
            >
              ›
            </Button>
          </div>
        </div>
      </Card>
    </div>
  );
}
