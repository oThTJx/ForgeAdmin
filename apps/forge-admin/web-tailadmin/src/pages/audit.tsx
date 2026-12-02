import {
  auditRowsToCsv,
  downloadText,
  formatDateTime,
  type AuditQuery,
  type AuditRow,
} from "@forge/admin-core";
import { ChevronDown, ChevronRight, Download, RefreshCw, Search } from "lucide-react";
import { Fragment, useCallback, useEffect, useState } from "react";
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
import { cn } from "../lib/utils";

export function AuditPage() {
  const { tr, locale } = useAdmin();
  const [rows, setRows] = useState<AuditRow[]>([]);
  const [loading, setLoading] = useState(true);
  const [resource, setResource] = useState("");
  const [action, setAction] = useState("");
  const [actor, setActor] = useState("");
  const [expanded, setExpanded] = useState<string | null>(null);

  const load = useCallback(
    async (query?: AuditQuery) => {
      setLoading(true);
      try {
        const body = await adminApi.audit({ limit: 500, ...query });
        setRows(body.data ?? []);
      } catch (error) {
        toast.error((error as Error).message);
      } finally {
        setLoading(false);
      }
    },
    [],
  );

  useEffect(() => {
    void load();
  }, [load]);

  const exportCsv = () => {
    downloadText(auditRowsToCsv(rows), "audit.csv", "text/csv;charset=utf-8");
    toast.success(tr("common.saved"));
  };

  const exportJson = () => {
    downloadText(JSON.stringify(rows, null, 2), "audit.json", "application/json;charset=utf-8");
    toast.success(tr("common.saved"));
  };

  return (
    <div className="space-y-4">
      <PageHeader
        title={tr("audit.title")}
        description={tr("audit.limitReached", { count: 500 })}
        actions={
          <>
            <Button variant="outline" size="sm" onClick={() => void load({ resource_id: resource || undefined, action: action || undefined, actor_user_id: actor || undefined })}>
              <RefreshCw className="size-4" /> {tr("common.refresh")}
            </Button>
            <Button variant="outline" size="sm" onClick={exportCsv}><Download className="size-4" /> {tr("audit.exportCsv")}</Button>
            <Button variant="outline" size="sm" onClick={exportJson}><Download className="size-4" /> {tr("audit.exportJson")}</Button>
          </>
        }
      />
      <Card className="p-4">
        <div className="flex flex-wrap items-end gap-3">
          <div className="space-y-1"><p className="text-xs text-muted-foreground">{tr("audit.resource")}</p><Input className="w-44" value={resource} onChange={(event) => setResource(event.target.value)} placeholder="orders / users" /></div>
          <div className="space-y-1"><p className="text-xs text-muted-foreground">{tr("audit.action")}</p><Input className="w-44" value={action} onChange={(event) => setAction(event.target.value)} placeholder="create / update" /></div>
          <div className="space-y-1"><p className="text-xs text-muted-foreground">{tr("audit.actor")}</p><Input className="w-44" value={actor} onChange={(event) => setActor(event.target.value)} /></div>
          <Button onClick={() => void load({ resource_id: resource || undefined, action: action || undefined, actor_user_id: actor || undefined })}>
            <Search className="size-4" /> {tr("common.search")}
          </Button>
        </div>
      </Card>
      <Card>
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead className="w-8" />
              <TableHead>{tr("common.time")}</TableHead>
              <TableHead>{tr("audit.resource")}</TableHead>
              <TableHead>{tr("audit.action")}</TableHead>
              <TableHead>{tr("audit.record")}</TableHead>
              <TableHead>{tr("audit.actor")}</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {loading ? (
              <TableRow><TableCell colSpan={6}><Skeleton className="h-6 w-full" /></TableCell></TableRow>
            ) : rows.length ? (
              rows.map((row) => (
                <Fragment key={row.id}>
                  <TableRow>
                    <TableCell>
                      <button type="button" className="rounded p-1 hover:bg-accent" onClick={() => setExpanded(expanded === row.id ? null : row.id)}>
                        {expanded === row.id ? <ChevronDown className="size-3.5" /> : <ChevronRight className="size-3.5" />}
                      </button>
                    </TableCell>
                    <TableCell className="text-xs text-muted-foreground">{formatDateTime(row.at, locale)}</TableCell>
                    <TableCell><Badge>{row.resource_id}</Badge></TableCell>
                    <TableCell><Badge variant="secondary">{row.action}</Badge></TableCell>
                    <TableCell><code className="text-xs">{row.record_id ?? "-"}</code></TableCell>
                    <TableCell className="text-xs text-muted-foreground">{row.actor_user_id ?? "-"}</TableCell>
                  </TableRow>
                  {expanded === row.id ? (
                    <TableRow className={cn("bg-muted/30 hover:bg-muted/30")}>
                      <TableCell colSpan={6}>
                        <pre className="max-h-64 overflow-auto rounded-lg bg-muted p-3 text-xs scrollbar-thin">
                          {JSON.stringify({ before: row.before, after: row.after }, null, 2)}
                        </pre>
                      </TableCell>
                    </TableRow>
                  ) : null}
                </Fragment>
              ))
            ) : (
              <TableRow><TableCell colSpan={6}><EmptyState title={tr("common.noData")} /></TableCell></TableRow>
            )}
          </TableBody>
        </Table>
      </Card>
    </div>
  );
}
