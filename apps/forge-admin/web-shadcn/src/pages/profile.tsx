import type { Identity } from "@forge/admin-core";
import { Loader2, Lock, ShieldCheck } from "lucide-react";
import { useEffect, useState } from "react";
import { useNavigate } from "react-router";
import { toast } from "sonner";
import { PageHeader } from "../components/page";
import {
  Avatar,
  AvatarFallback,
  Badge,
  Button,
  Card,
  CardContent,
  CardHeader,
  CardTitle,
  Input,
  Label,
} from "../components/ui";
import { authApi, client } from "../lib/api";
import { useAdmin } from "../lib/admin";

export function ProfilePage() {
  const { tr, logout } = useAdmin();
  const navigate = useNavigate();
  const [me, setMe] = useState<Identity | null>(null);
  const [depts, setDepts] = useState<Record<string, string>>({});
  const [roles, setRoles] = useState<Record<string, string>>({});
  const [oldPassword, setOldPassword] = useState("");
  const [newPassword, setNewPassword] = useState("");
  const [confirmPassword, setConfirmPassword] = useState("");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    void authApi.me(true).then(async (identity) => {
      setMe(identity);
      const [deptRows, roleRows] = await Promise.all([
        client.get<{ data: Array<{ id: string; name: string }> }>("/admin/depts?_limit=200").then((body) => body.data ?? []).catch(() => []),
        client.get<{ data: Array<{ id: string; name: string }> }>("/admin/roles?_limit=200").then((body) => body.data ?? []).catch(() => []),
      ]);
      setDepts(Object.fromEntries(deptRows.map((row) => [row.id, row.name])));
      setRoles(Object.fromEntries(roleRows.map((row) => [row.id, row.name])));
    });
  }, []);

  const changePassword = async () => {
    if (newPassword.length < 8) {
      toast.error(tr("users.passwordRule"));
      return;
    }
    if (newPassword !== confirmPassword) {
      toast.error(tr("errors.bad_request"));
      return;
    }
    setSaving(true);
    try {
      await authApi.changePassword(oldPassword, newPassword);
      toast.success(tr("auth.passwordChanged"));
      await logout();
      navigate("/login");
    } catch (error) {
      toast.error((error as Error).message);
    } finally {
      setSaving(false);
    }
  };

  const roleIds = Array.isArray(me?.role_ids) ? me!.role_ids : [];
  const deptId = me?.dept_id ? String(me.dept_id) : "";

  return (
    <div className="space-y-4">
      <PageHeader title={tr("profile.title")} />
      <div className="grid gap-4 lg:grid-cols-[1fr_1.2fr]">
        <Card>
          <CardHeader><CardTitle>{tr("profile.account")}</CardTitle></CardHeader>
          <CardContent className="space-y-4">
            <div className="flex items-center gap-4">
              <Avatar className="size-16">
                <AvatarFallback className="text-xl">{(me?.username ?? "U").slice(0, 1).toUpperCase()}</AvatarFallback>
              </Avatar>
              <div>
                <p className="text-lg font-semibold">{me?.username ?? "-"}</p>
                <div className="mt-1 flex flex-wrap gap-1.5">
                  <Badge variant={me?.status === "disabled" ? "destructive" : "success"}>{me?.status === "disabled" ? tr("users.disabled") : tr("users.active")}</Badge>
                  {deptId ? <Badge variant="secondary">{depts[deptId] ?? deptId}</Badge> : null}
                  {roleIds.map((id) => <Badge key={id}>{roles[id] ?? id}</Badge>)}
                </div>
              </div>
            </div>
            <dl className="grid gap-3 text-sm sm:grid-cols-2">
              <div><dt className="text-xs text-muted-foreground">ID</dt><dd className="mt-0.5">{me?.id ?? "-"}</dd></div>
              <div><dt className="text-xs text-muted-foreground">{tr("auth.username")}</dt><dd className="mt-0.5">{me?.username ?? "-"}</dd></div>
              <div><dt className="text-xs text-muted-foreground">{tr("profile.dept")}</dt><dd className="mt-0.5">{deptId ? (depts[deptId] ?? deptId) : "-"}</dd></div>
              <div><dt className="text-xs text-muted-foreground">{tr("profile.roles")}</dt><dd className="mt-0.5">{roleIds.length ? roleIds.map((id) => roles[id] ?? id).join(", ") : "-"}</dd></div>
              <div><dt className="text-xs text-muted-foreground">{tr("layout.language")}</dt><dd className="mt-0.5">{me?.locale ?? "-"}</dd></div>
            </dl>
          </CardContent>
        </Card>

        <Card>
          <CardHeader>
            <CardTitle className="flex items-center gap-2"><ShieldCheck className="size-4" /> {tr("profile.security")}</CardTitle>
          </CardHeader>
          <CardContent className="space-y-4">
            <p className="text-xs text-muted-foreground">{tr("profile.changeHint")}</p>
            <div className="space-y-1.5">
              <Label>{tr("auth.oldPassword")}</Label>
              <div className="relative"><Lock className="absolute left-3 top-2.5 size-4 text-muted-foreground" /><Input className="pl-9" type="password" value={oldPassword} onChange={(event) => setOldPassword(event.target.value)} autoComplete="current-password" /></div>
            </div>
            <div className="space-y-1.5">
              <Label>{tr("auth.newPassword")}</Label>
              <div className="relative"><Lock className="absolute left-3 top-2.5 size-4 text-muted-foreground" /><Input className="pl-9" type="password" value={newPassword} onChange={(event) => setNewPassword(event.target.value)} autoComplete="new-password" /></div>
            </div>
            <div className="space-y-1.5">
              <Label>{tr("common.confirm")}</Label>
              <Input type="password" value={confirmPassword} onChange={(event) => setConfirmPassword(event.target.value)} autoComplete="new-password" />
            </div>
            <Button disabled={saving} onClick={() => void changePassword()}>
              {saving ? <Loader2 className="size-4 animate-spin" /> : null}
              {tr("auth.changePassword")}
            </Button>
          </CardContent>
        </Card>
      </div>
    </div>
  );
}
