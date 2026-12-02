import {
  formatBytes,
  formatDateTime,
  formatUptime,
  percentUsed,
  type MonitorSnapshot,
} from "@forge/admin-core";
import { Cpu, Gauge, HardDrive, MemoryStick, RefreshCw, Server } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";
import { PageHeader } from "../components/page";
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, EmptyState, Skeleton, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "../components/ui";
import { adminApi } from "../lib/api";
import { useAdmin } from "../lib/admin";

export function ServerMonitorPage() {
  const { tr, locale } = useAdmin();
  const [snapshot, setSnapshot] = useState<MonitorSnapshot | null>(null);
  const [dbOk, setDbOk] = useState<boolean | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshedAt, setRefreshedAt] = useState(0);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setSnapshot(await adminApi.monitor());
      setRefreshedAt(Date.now());
    } catch (error) {
      toast.error((error as Error).message || tr("server.loadFailed"));
    } finally {
      setLoading(false);
    }
    try {
      await adminApi.ready();
      setDbOk(true);
    } catch {
      setDbOk(false);
    }
  }, [tr]);

  useEffect(() => {
    void load();
    const timer = window.setInterval(() => void load(), 10_000);
    return () => window.clearInterval(timer);
  }, [load]);

  const cpu = snapshot?.cpu.usage_percent ?? 0;
  const memory = snapshot ? percentUsed(snapshot.memory.used, snapshot.memory.total) : 0;

  return (
    <div className="space-y-4">
      <PageHeader
        title={tr("server.title")}
        description={tr("server.autoRefresh")}
        actions={<Button variant="outline" size="sm" onClick={() => void load()}><RefreshCw className="size-4" /> {tr("common.refresh")}</Button>}
      />
      <div className="grid gap-3 md:grid-cols-3">
        <Card><CardHeader className="pb-2"><CardTitle className="flex items-center gap-2 text-sm"><Cpu className="size-4 text-primary" /> {tr("server.cpu")}</CardTitle></CardHeader><CardContent><p className="text-3xl font-semibold">{loading ? "-" : `${cpu.toFixed(1)}%`}</p><div className="mt-3 h-2 rounded-full bg-muted"><div className="h-2 rounded-full bg-primary" style={{ width: `${cpu}%` }} /></div><p className="mt-2 text-xs text-muted-foreground">{tr("server.cores")}: {snapshot?.cpu.cores ?? "-"} · {snapshot?.cpu.brand ?? "-"}</p></CardContent></Card>
        <Card><CardHeader className="pb-2"><CardTitle className="flex items-center gap-2 text-sm"><MemoryStick className="size-4 text-emerald-500" /> {tr("server.memory")}</CardTitle></CardHeader><CardContent><p className="text-3xl font-semibold">{loading ? "-" : `${memory}%`}</p><div className="mt-3 h-2 rounded-full bg-muted"><div className="h-2 rounded-full bg-emerald-500" style={{ width: `${memory}%` }} /></div><p className="mt-2 text-xs text-muted-foreground">{snapshot ? `${formatBytes(snapshot.memory.used)} / ${formatBytes(snapshot.memory.total)}` : "-"}</p></CardContent></Card>
        <Card><CardHeader className="pb-2"><CardTitle className="flex items-center gap-2 text-sm"><Gauge className="size-4 text-amber-500" /> {tr("server.process")}</CardTitle></CardHeader><CardContent><p className="text-3xl font-semibold">{snapshot ? formatBytes(snapshot.process.rss_bytes) : "-"}</p><p className="mt-2 text-xs text-muted-foreground">{tr("server.cpuUsage")}: {snapshot ? `${snapshot.process.cpu_percent.toFixed(1)}%` : "-"} · {tr("server.threads")}: {snapshot?.process.threads ?? "-"}</p></CardContent></Card>
      </div>

      <Card>
        <CardHeader className="flex-row items-center justify-between">
          <CardTitle className="flex items-center gap-2 text-sm"><Server className="size-4" /> {tr("server.host")}</CardTitle>
          <div className="flex items-center gap-2 text-xs text-muted-foreground">
            <span>{tr("server.refreshedAt", { time: formatDateTime(refreshedAt, locale) })}</span>
            {dbOk === null ? null : <Badge variant={dbOk ? "success" : "destructive"}>{dbOk ? tr("server.dbOk") : tr("server.dbDown")}</Badge>}
          </div>
        </CardHeader>
        <CardContent>
          {loading && !snapshot ? (
            <Skeleton className="h-16 w-full" />
          ) : (
            <div className="grid gap-4 text-sm sm:grid-cols-2 lg:grid-cols-3">
              <Info label={tr("server.hostname")} value={snapshot?.host.name ?? "-"} />
              <Info label={tr("server.os")} value={snapshot?.host.os ?? "-"} />
              <Info label={tr("server.kernel")} value={snapshot?.host.kernel ?? "-"} />
              <Info label={tr("server.arch")} value={snapshot?.host.arch ?? "-"} />
              <Info label={tr("server.uptime")} value={snapshot ? formatUptime(snapshot.host.uptime_secs) : "-"} />
              <Info label={tr("server.db")} value={dbOk === null ? "-" : dbOk ? tr("server.dbOk") : tr("server.dbDown")} />
            </div>
          )}
        </CardContent>
      </Card>

      <Card>
        <CardHeader><CardTitle className="flex items-center gap-2 text-sm"><HardDrive className="size-4" /> {tr("server.disks")}</CardTitle></CardHeader>
        <CardContent className="p-0">
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>{tr("server.mount")}</TableHead>
                <TableHead>{tr("server.fs")}</TableHead>
                <TableHead>{tr("server.total")}</TableHead>
                <TableHead>{tr("server.available")}</TableHead>
                <TableHead>{tr("server.usage")}</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {snapshot?.disks.length ? (
                snapshot.disks.map((disk) => {
                  const used = percentUsed(disk.total - disk.available, disk.total);
                  return (
                    <TableRow key={disk.mount}>
                      <TableCell>{disk.mount}</TableCell>
                      <TableCell>{disk.file_system}</TableCell>
                      <TableCell>{formatBytes(disk.total)}</TableCell>
                      <TableCell>{formatBytes(disk.available)}</TableCell>
                      <TableCell>
                        <div className="flex items-center gap-2">
                          <div className="h-1.5 w-32 rounded-full bg-muted"><div className={used > 85 ? "h-1.5 rounded-full bg-destructive" : "h-1.5 rounded-full bg-primary"} style={{ width: `${used}%` }} /></div>
                          <span className="text-xs text-muted-foreground">{used}%</span>
                        </div>
                      </TableCell>
                    </TableRow>
                  );
                })
              ) : (
                <TableRow><TableCell colSpan={5}><EmptyState title={tr("server.noDisks")} /></TableCell></TableRow>
              )}
            </TableBody>
          </Table>
        </CardContent>
      </Card>
    </div>
  );
}

function Info({ label, value }: { label: string; value: string }) {
  return (
    <div>
      <p className="text-xs text-muted-foreground">{label}</p>
      <p className="mt-0.5 font-medium">{value}</p>
    </div>
  );
}
