import type { JobEnvelope, JobsSnapshot, JobSchedule } from "@forge/admin-core";
import { Pencil, Plus, RefreshCw, Rocket, Trash2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";
import { useConfirm } from "../components/confirm";
import { PageHeader } from "../components/page";
import {
  Badge,
  Button,
  Card,
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  EmptyState,
  Input,
  Label,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Switch,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
  Tabs,
  TabsList,
  TabsTrigger,
  Textarea,
} from "../components/ui";
import { adminApi } from "../lib/api";
import { useAdmin } from "../lib/admin";

export function JobsPage() {
  const { tr } = useAdmin();
  const confirm = useConfirm();
  const [snapshot, setSnapshot] = useState<JobsSnapshot>({
    definitions: [],
    schedules: [],
    recent: [],
    dead_letters: [],
  });
  const [loading, setLoading] = useState(true);
  const [tab, setTab] = useState("schedules");
  const [enqueueOpen, setEnqueueOpen] = useState(false);
  const [scheduleOpen, setScheduleOpen] = useState(false);
  const [editing, setEditing] = useState<JobSchedule | null>(null);
  const [enqueueJob, setEnqueueJob] = useState("");
  const [enqueuePayload, setEnqueuePayload] = useState("{}");
  const [form, setForm] = useState({ job: "", cron: "* * * * *", payload: "{}", enabled: true });

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const body = await adminApi.jobs();
      setSnapshot(body.data);
    } catch (error) {
      toast.error((error as Error).message);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const parsePayload = (value: string): unknown | null => {
    if (!value.trim()) return {};
    try {
      return JSON.parse(value);
    } catch {
      toast.error(tr("jobs.payloadInvalid"));
      return null;
    }
  };

  const submitEnqueue = async () => {
    if (!enqueueJob) return;
    const payload = parsePayload(enqueuePayload);
    if (payload === null) return;
    try {
      await adminApi.enqueueJob(enqueueJob, payload);
      toast.success(tr("jobs.enqueued"));
      setEnqueueOpen(false);
      await load();
    } catch (error) {
      toast.error((error as Error).message);
    }
  };

  const openSchedule = (row?: JobSchedule) => {
    setEditing(row ?? null);
    setForm(
      row
        ? { job: row.job, cron: row.cron, payload: JSON.stringify(row.payload ?? {}), enabled: row.enabled }
        : { job: "", cron: "* * * * *", payload: "{}", enabled: true },
    );
    setScheduleOpen(true);
  };

  const submitSchedule = async () => {
    if (!form.job || !form.cron) return;
    const payload = parsePayload(form.payload);
    if (payload === null) return;
    const body = { job: form.job, cron: form.cron, payload, enabled: form.enabled };
    try {
      if (editing) await adminApi.updateSchedule(editing.id, body);
      else await adminApi.createSchedule(body);
      toast.success(tr("common.saved"));
      setScheduleOpen(false);
      await load();
    } catch (error) {
      toast.error((error as Error).message);
    }
  };

  const deleteSchedule = async (row: JobSchedule) => {
    const ok = await confirm({ title: tr("common.confirmDelete"), danger: true });
    if (!ok) return;
    try {
      await adminApi.deleteSchedule(row.id);
      toast.success(tr("common.deleted"));
      await load();
    } catch (error) {
      toast.error((error as Error).message);
    }
  };

  const requeue = async (id: string) => {
    try {
      await adminApi.requeueDead(id);
      toast.success(tr("jobs.requeued"));
      await load();
    } catch (error) {
      toast.error((error as Error).message);
    }
  };

  const discard = async (id: string) => {
    const ok = await confirm({ title: tr("jobs.discardConfirm"), danger: true });
    if (!ok) return;
    try {
      await adminApi.discardDead(id);
      toast.success(tr("jobs.discarded"));
      await load();
    } catch (error) {
      toast.error((error as Error).message);
    }
  };

  const jobOptions = snapshot.definitions.map((definition) => definition.name);

  return (
    <div className="space-y-4">
      <PageHeader
        title={tr("jobs.title")}
        actions={
          <>
            <Button variant="outline" size="sm" onClick={() => void load()}>
              <RefreshCw className={loading ? "size-4 animate-spin" : "size-4"} /> {tr("common.refresh")}
            </Button>
            <Button size="sm" onClick={() => setEnqueueOpen(true)}>
              <Rocket className="size-4" /> {tr("jobs.enqueue")}
            </Button>
          </>
        }
      />
      <Tabs value={tab} onValueChange={setTab} className="space-y-4">
        <TabsList>
          <TabsTrigger value="schedules">{tr("jobs.schedules")}</TabsTrigger>
          <TabsTrigger value="definitions">{tr("jobs.registered")}</TabsTrigger>
          <TabsTrigger value="recent">{tr("jobs.recent")}</TabsTrigger>
          <TabsTrigger value="dead">{tr("jobs.deadLetters")}</TabsTrigger>
        </TabsList>

        {tab === "schedules" ? (
          <Card>
            <div className="flex items-center justify-between border-b px-4 py-3">
              <span className="text-sm font-medium">{tr("jobs.schedules")}</span>
              <Button size="sm" onClick={() => openSchedule()}><Plus className="size-4" /> {tr("jobs.newSchedule")}</Button>
            </div>
            <Table>
              <TableHeader><TableRow><TableHead>{tr("jobs.job")}</TableHead><TableHead>{tr("jobs.cron")}</TableHead><TableHead>{tr("jobs.enabled")}</TableHead><TableHead>{tr("jobs.payload")}</TableHead><TableHead className="text-right">{tr("common.operations")}</TableHead></TableRow></TableHeader>
              <TableBody>
                {snapshot.schedules.length ? snapshot.schedules.map((row) => (
                  <TableRow key={row.id}>
                    <TableCell className="font-medium">{row.job}</TableCell>
                    <TableCell><code className="rounded bg-muted px-1.5 py-0.5 text-xs">{row.cron}</code></TableCell>
                    <TableCell><Badge variant={row.enabled ? "success" : "secondary"}>{row.enabled ? tr("common.enabled") : tr("common.disabled")}</Badge></TableCell>
                    <TableCell><code className="text-xs">{JSON.stringify(row.payload ?? {})}</code></TableCell>
                    <TableCell className="text-right">
                      <Button variant="ghost" size="icon" className="size-7" onClick={() => openSchedule(row)}><Pencil className="size-3.5" /></Button>
                      <Button variant="ghost" size="icon" className="size-7 text-destructive" onClick={() => void deleteSchedule(row)}><Trash2 className="size-3.5" /></Button>
                    </TableCell>
                  </TableRow>
                )) : (
                  <TableRow><TableCell colSpan={5}><EmptyState title={tr("jobs.scheduleEmpty")} /></TableCell></TableRow>
                )}
              </TableBody>
            </Table>
          </Card>
        ) : null}

        {tab === "definitions" ? (
          <Card>
            <Table>
              <TableHeader><TableRow><TableHead>{tr("common.name")}</TableHead><TableHead>{tr("jobs.permission")}</TableHead><TableHead>{tr("jobs.maxAttempts")}</TableHead><TableHead>{tr("jobs.retryable")}</TableHead></TableRow></TableHeader>
              <TableBody>
                {snapshot.definitions.map((row) => (
                  <TableRow key={row.name}>
                    <TableCell className="font-medium">{row.name}</TableCell>
                    <TableCell>{row.permission ?? "-"}</TableCell>
                    <TableCell>{row.max_attempts}</TableCell>
                    <TableCell><Badge variant={row.retryable ? "success" : "secondary"}>{row.retryable ? tr("common.yes") : tr("common.no")}</Badge></TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </Card>
        ) : null}

        {tab === "recent" ? (
          <Card>
            <Table>
              <TableHeader><TableRow><TableHead>ID</TableHead><TableHead>{tr("jobs.job")}</TableHead><TableHead>{tr("jobs.attempt")}</TableHead></TableRow></TableHeader>
              <TableBody>
                {snapshot.recent.length ? snapshot.recent.map((row: JobEnvelope) => (
                  <TableRow key={String(row.id ?? JSON.stringify(row))}>
                    <TableCell><code className="text-xs">{row.id}</code></TableCell>
                    <TableCell>{row.name}</TableCell>
                    <TableCell>{row.attempt ?? "-"}</TableCell>
                  </TableRow>
                )) : <TableRow><TableCell colSpan={3}><EmptyState title={tr("common.noData")} /></TableCell></TableRow>}
              </TableBody>
            </Table>
          </Card>
        ) : null}

        {tab === "dead" ? (
          <Card>
            <Table>
              <TableHeader><TableRow><TableHead>ID</TableHead><TableHead>{tr("jobs.job")}</TableHead><TableHead>{tr("common.message")}</TableHead><TableHead className="text-right">{tr("common.operations")}</TableHead></TableRow></TableHeader>
              <TableBody>
                {snapshot.dead_letters.length ? snapshot.dead_letters.map((row) => {
                  const id = row.envelope?.id;
                  return (
                    <TableRow key={id ?? JSON.stringify(row)}>
                      <TableCell><code className="text-xs">{id}</code></TableCell>
                      <TableCell>{row.envelope?.name}</TableCell>
                      <TableCell className="text-muted-foreground">{row.message}</TableCell>
                      <TableCell className="text-right">
                        {id ? (
                          <>
                            <Button variant="ghost" size="sm" onClick={() => void requeue(id)}>{tr("jobs.requeue")}</Button>
                            <Button variant="ghost" size="sm" className="text-destructive" onClick={() => void discard(id)}>{tr("jobs.discard")}</Button>
                          </>
                        ) : null}
                      </TableCell>
                    </TableRow>
                  );
                }) : <TableRow><TableCell colSpan={4}><EmptyState title={tr("jobs.deadEmpty")} /></TableCell></TableRow>}
              </TableBody>
            </Table>
          </Card>
        ) : null}
      </Tabs>

      <Dialog open={enqueueOpen} onOpenChange={setEnqueueOpen}>
        <DialogContent>
          <DialogHeader><DialogTitle>{tr("jobs.enqueueTitle")}</DialogTitle></DialogHeader>
          <div className="space-y-3">
            <div className="space-y-1.5">
              <Label>{tr("jobs.job")}</Label>
              <Select value={enqueueJob} onValueChange={setEnqueueJob}>
                <SelectTrigger><SelectValue placeholder={tr("jobs.selectJob")} /></SelectTrigger>
                <SelectContent>{jobOptions.map((name) => <SelectItem key={name} value={name}>{name}</SelectItem>)}</SelectContent>
              </Select>
            </div>
            <div className="space-y-1.5">
              <Label>Payload JSON</Label>
              <Textarea rows={4} value={enqueuePayload} onChange={(event) => setEnqueuePayload(event.target.value)} />
            </div>
          </div>
          <DialogFooter>
            <Button variant="outline" onClick={() => setEnqueueOpen(false)}>{tr("common.cancel")}</Button>
            <Button onClick={() => void submitEnqueue()}>{tr("jobs.enqueue")}</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={scheduleOpen} onOpenChange={setScheduleOpen}>
        <DialogContent>
          <DialogHeader><DialogTitle>{editing ? tr("jobs.scheduleTitleEdit") : tr("jobs.scheduleTitleNew")}</DialogTitle></DialogHeader>
          <div className="space-y-3">
            <div className="space-y-1.5">
              <Label>{tr("jobs.job")}</Label>
              <Select value={form.job} onValueChange={(value) => setForm((previous) => ({ ...previous, job: value }))}>
                <SelectTrigger><SelectValue placeholder={tr("jobs.selectJob")} /></SelectTrigger>
                <SelectContent>{jobOptions.map((name) => <SelectItem key={name} value={name}>{name}</SelectItem>)}</SelectContent>
              </Select>
            </div>
            <div className="space-y-1.5">
              <Label>{tr("jobs.cronLabel")}</Label>
              <Input value={form.cron} onChange={(event) => setForm((previous) => ({ ...previous, cron: event.target.value }))} />
            </div>
            <div className="space-y-1.5">
              <Label>Payload JSON</Label>
              <Textarea rows={3} value={form.payload} onChange={(event) => setForm((previous) => ({ ...previous, payload: event.target.value }))} />
            </div>
            <div className="flex items-center justify-between">
              <Label>{tr("jobs.enabled")}</Label>
              <Switch checked={form.enabled} onCheckedChange={(checked) => setForm((previous) => ({ ...previous, enabled: checked }))} />
            </div>
          </div>
          <DialogFooter>
            <Button variant="outline" onClick={() => setScheduleOpen(false)}>{tr("common.cancel")}</Button>
            <Button onClick={() => void submitSchedule()}>{tr("common.save")}</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
