import { AlertCircle, Languages, Loader2, Lock, ShieldCheck, User } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { useNavigate } from "react-router";
import { client } from "../lib/api";
import { useAdmin } from "../lib/admin";
import {
  Button,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
  Input,
  Label,
} from "../components/ui";

type Challenge = { id: string; image_base64: string };

export function LoginPage() {
  const { tr, login, locale, setLocale, themeMode, setThemeMode } = useAdmin();
  const navigate = useNavigate();
  const [username, setUsername] = useState("admin");
  const [password, setPassword] = useState("");
  const [entry, setEntry] = useState("admin");
  const [captchaCode, setCaptchaCode] = useState("");
  const [challenge, setChallenge] = useState<Challenge | null>(null);
  const [captchaRequired, setCaptchaRequired] = useState(false);
  const [advanced, setAdvanced] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const loadCaptcha = useCallback(async () => {
    try {
      setChallenge(await client.get<Challenge>("/auth/captcha"));
    } catch (err) {
      setError((err as Error).message);
    }
  }, []);

  useEffect(() => {
    let cancelled = false;
    void client
      .get<{ captcha_required: boolean }>("/auth/login-config")
      .then(async (config) => {
        if (cancelled) return;
        setCaptchaRequired(config.captcha_required);
        if (config.captcha_required) await loadCaptcha();
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [loadCaptcha]);

  const submit = async () => {
    setError(null);
    setBusy(true);
    try {
      await login({
        username,
        password,
        entry: entry || "admin",
        captcha_id: challenge?.id,
        captcha_code: captchaCode || undefined,
      });
      navigate("/dashboard");
    } catch (err) {
      const failure = err as Error & { code?: string };
      setError(
        captchaRequired && failure.code === "bad_request"
          ? tr("auth.captchaInvalid")
          : (failure.message ?? tr("auth.loginFailed")),
      );
      if (captchaRequired) {
        setCaptchaCode("");
        void loadCaptcha();
      }
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="relative flex min-h-screen items-center justify-center overflow-hidden bg-background px-4 py-10">
      <div className="pointer-events-none absolute -left-40 -top-40 size-[520px] rounded-full bg-primary/20 blur-[120px]" />
      <div className="pointer-events-none absolute -bottom-40 -right-32 size-[460px] rounded-full bg-violet-500/20 blur-[120px]" />
      <div className="absolute right-5 top-5 flex items-center gap-1">
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button variant="ghost" size="icon">
              <Languages className="size-4" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            <DropdownMenuItem onClick={() => void setLocale("zh-CN")} className={locale === "zh-CN" ? "bg-accent" : ""}>
              简体中文
            </DropdownMenuItem>
            <DropdownMenuItem onClick={() => void setLocale("en-US")} className={locale === "en-US" ? "bg-accent" : ""}>
              English
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
        <Button variant="ghost" size="sm" onClick={() => setThemeMode(themeMode === "dark" ? "light" : "dark")}>
          {themeMode === "dark" ? tr("theme.light") : tr("theme.dark")}
        </Button>
      </div>

      <div className="relative grid w-full max-w-5xl gap-10 lg:grid-cols-[1.05fr_1fr]">
        <section className="hidden flex-col justify-center lg:flex">
          <div className="mb-6 flex size-12 items-center justify-center rounded-2xl bg-primary text-xl font-black text-primary-foreground shadow-lg shadow-primary/30">
            F
          </div>
          <h1 className="text-4xl font-semibold tracking-tight">Forge Admin</h1>
          <p className="mt-3 max-w-md text-muted-foreground">{tr("auth.brandTagline")}</p>
          <ul className="mt-8 space-y-3 text-sm text-muted-foreground">
            <li className="flex items-center gap-2">
              <ShieldCheck className="size-4 text-primary" /> RBAC · field & record scope · audit
            </li>
            <li className="flex items-center gap-2">
              <ShieldCheck className="size-4 text-primary" /> HttpOnly session · captcha · lockout
            </li>
            <li className="flex items-center gap-2">
              <ShieldCheck className="size-4 text-primary" /> shadcn/ui shell · shared admin core
            </li>
          </ul>
        </section>

        <section className="rounded-2xl border bg-card p-8 shadow-xl">
          <h2 className="text-2xl font-semibold tracking-tight">{tr("auth.signInTitle")}</h2>
          <p className="mt-1 text-sm text-muted-foreground">{tr("auth.signInSubtitle")}</p>

          {error ? (
            <div className="mt-5 flex items-start gap-2 rounded-lg border border-destructive/30 bg-destructive/10 px-3 py-2 text-sm text-destructive">
              <AlertCircle className="mt-0.5 size-4 shrink-0" />
              <span>{error}</span>
            </div>
          ) : null}

          <form
            className="mt-6 space-y-4"
            onSubmit={(event) => {
              event.preventDefault();
              void submit();
            }}
          >
            <div className="space-y-1.5">
              <Label>{tr("auth.username")}</Label>
              <div className="relative">
                <User className="absolute left-3 top-2.5 size-4 text-muted-foreground" />
                <Input
                  className="pl-9"
                  value={username}
                  onChange={(event) => setUsername(event.target.value)}
                  autoComplete="username"
                  required
                />
              </div>
            </div>
            <div className="space-y-1.5">
              <Label>{tr("auth.password")}</Label>
              <div className="relative">
                <Lock className="absolute left-3 top-2.5 size-4 text-muted-foreground" />
                <Input
                  className="pl-9"
                  type="password"
                  value={password}
                  onChange={(event) => setPassword(event.target.value)}
                  autoComplete="current-password"
                  required
                />
              </div>
            </div>
            {captchaRequired ? (
              <div className="space-y-1.5">
                <Label>{tr("auth.captcha")}</Label>
                <div className="flex items-center gap-2">
                  <Input
                    value={captchaCode}
                    onChange={(event) => setCaptchaCode(event.target.value)}
                    placeholder={tr("auth.captchaPlaceholder")}
                    required
                  />
                  {challenge ? (
                    <button type="button" onClick={() => void loadCaptcha()} title={tr("auth.captchaRefresh")}>
                      <img
                        src={`data:image/png;base64,${challenge.image_base64}`}
                        alt={tr("auth.captcha")}
                        className="h-9 rounded-md border"
                      />
                    </button>
                  ) : null}
                </div>
              </div>
            ) : null}
            <button
              type="button"
              className="text-xs text-muted-foreground underline-offset-4 hover:underline"
              onClick={() => setAdvanced((value) => !value)}
            >
              {tr("auth.entry")}
            </button>
            {advanced ? (
              <div className="space-y-1.5">
                <Label>{tr("auth.entry")}</Label>
                <Input value={entry} onChange={(event) => setEntry(event.target.value)} />
                <p className="text-xs text-muted-foreground">{tr("auth.entryHint")}</p>
              </div>
            ) : null}
            <Button type="submit" className="w-full" size="lg" disabled={busy}>
              {busy ? <Loader2 className="size-4 animate-spin" /> : null}
              {tr("auth.login")}
            </Button>
          </form>

          <p className="mt-5 flex items-center justify-center gap-1.5 text-xs text-muted-foreground">
            <ShieldCheck className="size-3.5" /> {tr("auth.secure")}
          </p>
        </section>
      </div>
    </div>
  );
}
