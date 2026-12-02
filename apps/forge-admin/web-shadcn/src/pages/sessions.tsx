import { formatDateTime, type SessionRow } from "@forge/admin-core";
import { LogOut, RefreshCw } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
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
  Tooltip,
} from "../components/ui";
import { adminApi } from "../lib/api";
import { useAdmin } from "../lib/admin";

export function SessionsPage() {
  const { tr, locale } = useAdmin();
  const confirm = useConfirm();
  const [rows, setRows] = useState<SessionRow[]>([]);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const body = await adminApi.sessions();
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

  const kick = async (id: string) => {
    const ok = await confirm({ title: `${tr("sessions.kick")}?`, danger: true });
    if (!ok) return;
    try {
      await adminApi.kickSession(id);
      toast.success(tr("common.kicked"));
      await load();
    } catch (error) {
      toast.error((error as Error).message);
    }
  };

  return (
    <div className="space-y-4">
      <PageHeader
        title={tr("sessions.title")}
        actions={
          <Button variant="outline" size="sm" onClick={() => void load()}>
            <RefreshCw className="size-4" /> {tr("common.refresh")}
          </Button>
        }
      />
      <Card>
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>{tr("sessions.session")}</TableHead>
              <TableHead>{tr("sessions.user")}</TableHead>
              <TableHead>{tr("sessions.entry")}</TableHead>
              <TableHead>perm_version</TableHead>
              <TableHead>{tr("sessions.created")}</TableHead>
              <TableHead>{tr("sessions.expires")}</TableHead>
              <TableHead className="text-right">{tr("common.operations")}</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {loading ? (
              <TableRow>
                <TableCell colSpan={7}>
                  <Skeleton className="h-6 w-full" />
                </TableCell>
              </TableRow>
            ) : rows.length ? (
              rows.map((row) => (
                <TableRow key={row.id}>
                  <TableCell>
                    <Tooltip content={row.id}>
                      <code className="text-xs">{row.id.slice(0, 8)}…</code>
                    </Tooltip>
                  </TableCell>
                  <TableCell>{row.user_id}</TableCell>
                  <TableCell>{row.entry_id ? <Badge variant="secondary">{row.entry_id}</Badge> : "-"}</TableCell>
                  <TableCell>{row.perm_version ?? "-"}</TableCell>
                  <TableCell className="text-xs text-muted-foreground">
                    {formatDateTime(row.created_at_unix, locale)}
                  </TableCell>
                  <TableCell className="text-xs text-muted-foreground">
                    {formatDateTime(row.expires_at_unix, locale)}
                  </TableCell>
                  <TableCell className="text-right">
                    <Button
                      variant="ghost"
                      size="sm"
                      className="text-destructive hover:text-destructive"
                      onClick={() => void kick(row.id)}
                    >
                      <LogOut className="size-3.5" /> {tr("sessions.kick")}
                    </Button>
                  </TableCell>
                </TableRow>
              ))
            ) : (
              <TableRow>
                <TableCell colSpan={7}>
                  <EmptyState title={tr("common.noData")} />
                </TableCell>
              </TableRow>
            )}
          </TableBody>
        </Table>
      </Card>
    </div>
  );
}
