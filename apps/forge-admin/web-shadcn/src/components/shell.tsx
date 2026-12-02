import {
  timeAgo,
  menuTrail,
  type MenuItem,
  type NavNode,
  type NotificationRow,
} from "@forge/admin-core";
import {
  Activity,
  Bell,
  BookOpen,
  Boxes,
  Building2,
  ChevronDown,
  ChevronRight,
  Contact,
  Database,
  FolderOpen,
  Home,
  Languages,
  LayoutDashboard,
  Loader2,
  LogOut,
  Menu as MenuIcon,
  MonitorSmartphone,
  Moon,
  PanelLeft,
  ScrollText,
  Search,
  Server,
  Settings2,
  ShieldCheck,
  Sun,
  User,
  Users,
  X,
} from "lucide-react";
import {
  Suspense,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useLocation, useNavigate } from "react-router";
import { toast } from "sonner";
import { adminApi } from "../lib/api";
import { useAdmin, type ThemeMode } from "../lib/admin";
import { cn } from "../lib/utils";
import { componentRegistry } from "../registry";
import {
  Avatar,
  AvatarFallback,
  Badge,
  Button,
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
  Input,
  Popover,
  PopoverContent,
  PopoverTrigger,
  Separator,
  Tooltip,
} from "./ui";

const COLLAPSE_KEY = "forge_shadcn_collapsed";

type AppTab = {
  path: string;
  title: string;
  componentKey: string;
  closable: boolean;
};

function iconFor(key: string): ReactNode {
  switch (key) {
    case "dashboard":
      return <LayoutDashboard className="size-4" />;
    case "users":
      return <Users className="size-4" />;
    case "roles":
      return <ShieldCheck className="size-4" />;
    case "menus":
      return <MenuIcon className="size-4" />;
    case "depts":
      return <Building2 className="size-4" />;
    case "dicts":
      return <BookOpen className="size-4" />;
    case "params":
      return <Settings2 className="size-4" />;
    case "sessions":
      return <MonitorSmartphone className="size-4" />;
    case "login-logs":
      return <ScrollText className="size-4" />;
    case "audit":
      return <Activity className="size-4" />;
    case "monitor":
      return <Server className="size-4" />;
    case "jobs":
      return <Database className="size-4" />;
    case "files":
      return <FolderOpen className="size-4" />;
    case "orders":
      return <Boxes className="size-4" />;
    case "crm":
      return <Contact className="size-4" />;
    case "profile":
      return <User className="size-4" />;
    default:
      return <Boxes className="size-4" />;
  }
}

function readCollapsed(): boolean {
  try {
    return localStorage.getItem(COLLAPSE_KEY) === "1";
  } catch {
    return false;
  }
}

export function Shell() {
  const {
    identity,
    flat,
    nav,
    tree,
    home,
    locale,
    setLocale,
    tr,
    logout,
    themeMode,
    dark,
    setThemeMode,
  } = useAdmin();
  const navigate = useNavigate();
  const location = useLocation();
  const [collapsed, setCollapsed] = useState(readCollapsed);
  const [mobileOpen, setMobileOpen] = useState(false);
  const [tabs, setTabs] = useState<AppTab[]>([]);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [commandOpen, setCommandOpen] = useState(false);
  const [notifications, setNotifications] = useState<NotificationRow[]>([]);
  const [unread, setUnread] = useState(0);
  const [openGroups, setOpenGroups] = useState<Record<string, boolean>>({});

  const active = location.pathname;

  useEffect(() => {
    if (!flat || !flat.length) return;
    if (active === "/login") return;
    const target = flat.find((item) => item.path === active);
    if (!target) {
      navigate(home, { replace: true });
      return;
    }
    setTabs((previous) => {
      const next = [...previous];
      const root = flat[0];
      if (root && !next.some((tab) => tab.path === root.path)) {
        next.push({ path: root.path, title: root.title, componentKey: root.componentKey, closable: false });
      }
      if (!next.some((tab) => tab.path === target.path)) {
        next.push({
          path: target.path,
          title: target.title,
          componentKey: target.componentKey,
          closable: target.path !== home,
        });
      }
      return next;
    });
  }, [flat, active, home, navigate]);

  useEffect(() => {
    setTabs((previous) =>
      previous.map((tab) => {
        const item = flat?.find((entry) => entry.path === tab.path);
        return item ? { ...tab, title: item.title } : tab;
      }),
    );
  }, [flat, locale]);

  useEffect(() => {
    setOpenGroups((previous) => {
      const next = { ...previous };
      for (const node of nav) {
        if (node.children?.length && next[node.key] === undefined) next[node.key] = true;
      }
      return next;
    });
  }, [nav]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setCommandOpen((open) => !open);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const loadNotifications = useCallback(async () => {
    try {
      const body = await adminApi.notifications(8);
      setNotifications(body.data ?? []);
      setUnread(body.unread ?? 0);
    } catch {
      /* never break the shell */
    }
  }, []);

  useEffect(() => {
    void loadNotifications();
    const timer = window.setInterval(() => void loadNotifications(), 60_000);
    return () => window.clearInterval(timer);
  }, [loadNotifications]);

  const trail = useMemo(() => {
    if (!tree) return [];
    const items = menuTrail(tree, active, locale);
    if (items.length) return items;
    if (active === "/profile") return [tr("layout.profile")];
    return [];
  }, [tree, active, locale, tr]);

  const toggleCollapsed = () => {
    const next = !collapsed;
    setCollapsed(next);
    try {
      localStorage.setItem(COLLAPSE_KEY, next ? "1" : "0");
    } catch {
      /* private mode */
    }
  };

  const openTab = (path: string) => {
    navigate(path);
    setMobileOpen(false);
  };

  const closeTab = (path: string) => {
    setTabs((previous) => {
      const target = previous.find((tab) => tab.path === path);
      if (!target?.closable) return previous;
      return previous.filter((tab) => tab.path !== path);
    });
    if (active === path) {
      const fallback = tabs.filter((tab) => tab.path !== path).slice(-1)[0]?.path ?? home;
      navigate(fallback);
    }
  };

  const closeOthers = (path: string) => {
    setTabs((previous) => previous.filter((tab) => !tab.closable || tab.path === path));
    if (active !== path) navigate(path);
  };

  const closeAll = () => {
    setTabs((previous) => previous.filter((tab) => !tab.closable));
    navigate(home);
  };

  const cycleTheme = () => {
    setThemeMode(dark ? "light" : "dark");
  };

  const markAllRead = async () => {
    try {
      await adminApi.markAllNotificationsRead();
      toast.success(tr("notifications.markAllRead"));
      await loadNotifications();
    } catch (error) {
      toast.error((error as Error).message);
    }
  };

  const openNotification = async (row: NotificationRow) => {
    if (!row.read_at_unix) {
      try {
        await adminApi.markNotificationsRead([row.id]);
      } catch {
        /* reconcile on refresh */
      }
      void loadNotifications();
    }
    if (row.link) navigate(row.link);
  };

  const renderNav = (nodes: NavNode[], depth = 0): ReactNode =>
    nodes.map((node) => {
      if (!node.children?.length) {
        const isActive = node.path === active;
        return (
          <button
            key={node.key}
            type="button"
            onClick={() => node.path && openTab(node.path)}
            className={cn(
              "group flex w-full items-center gap-3 rounded-lg px-3 py-2 text-sm transition-colors",
              isActive
                ? "bg-sidebar-accent font-medium text-foreground"
                : "text-sidebar-foreground hover:bg-sidebar-accent/60 hover:text-foreground",
              collapsed && "justify-center px-2",
            )}
            style={{ paddingLeft: collapsed ? undefined : 12 + depth * 12 }}
          >
            {iconFor(node.iconKey)}
            {collapsed ? null : <span className="truncate">{node.title}</span>}
          </button>
        );
      }
      const open = openGroups[node.key] ?? true;
      return (
        <div key={node.key} className="space-y-1">
          <button
            type="button"
            onClick={() =>
              collapsed
                ? setCollapsed(false)
                : setOpenGroups((previous) => ({ ...previous, [node.key]: !open }))
            }
            className={cn(
              "flex w-full items-center gap-3 rounded-lg px-3 py-2 text-sm text-sidebar-foreground transition-colors hover:bg-sidebar-accent/60 hover:text-foreground",
              collapsed && "justify-center px-2",
            )}
          >
            {iconFor(node.iconKey)}
            {collapsed ? null : (
              <>
                <span className="flex-1 truncate text-left">{node.title}</span>
                {open ? <ChevronDown className="size-4 opacity-60" /> : <ChevronRight className="size-4 opacity-60" />}
              </>
            )}
          </button>
          {open && !collapsed ? <div className="space-y-1">{renderNav(node.children, depth + 1)}</div> : null}
        </div>
      );
    });

  return (
    <div className="min-h-screen bg-background">
      {mobileOpen ? (
        <div className="fixed inset-0 z-40 bg-black/40 lg:hidden" onClick={() => setMobileOpen(false)} />
      ) : null}
      <aside
        className={cn(
          "fixed inset-y-0 left-0 z-50 flex w-64 flex-col border-r border-border bg-sidebar transition-transform lg:z-30 lg:translate-x-0",
          collapsed ? "lg:w-16" : "lg:w-64",
          mobileOpen ? "translate-x-0" : "-translate-x-full",
        )}
      >
        <div className={cn("flex h-14 items-center gap-2 px-4", collapsed && "justify-center px-0")}>
          <span className="flex size-8 items-center justify-center rounded-lg bg-primary text-sm font-bold text-primary-foreground shadow-sm">
            F
          </span>
          {collapsed ? null : (
            <div className="flex flex-col leading-tight">
              <span className="text-sm font-semibold">Forge Admin</span>
              <span className="text-[10px] uppercase tracking-widest text-muted-foreground">shadcn</span>
            </div>
          )}
          <Button
            variant="ghost"
            size="icon"
            className="ml-auto lg:hidden"
            onClick={() => setMobileOpen(false)}
          >
            <X className="size-4" />
          </Button>
        </div>
        <nav className="flex-1 space-y-1 overflow-y-auto px-2 pb-4 scrollbar-thin">{renderNav(nav)}</nav>
        <div className={cn("flex items-center justify-between border-t px-4 py-3 text-xs text-muted-foreground", collapsed && "justify-center px-0")}>
          {collapsed ? null : <span>v0.1</span>}
          <Button variant="ghost" size="icon" onClick={toggleCollapsed} className="hidden lg:inline-flex">
            <PanelLeft className="size-4" />
          </Button>
        </div>
      </aside>

      <div className={cn("flex min-h-screen flex-col transition-[padding]", collapsed ? "lg:pl-16" : "lg:pl-64")}>
        <header className="sticky top-0 z-20 flex h-14 items-center gap-2 border-b border-border bg-background/80 px-3 backdrop-blur lg:px-5">
          <Button variant="ghost" size="icon" className="lg:hidden" onClick={() => setMobileOpen(true)}>
            <MenuIcon className="size-4" />
          </Button>
          <div className="flex min-w-0 items-center gap-1.5 text-sm text-muted-foreground">
            <Home className="size-3.5" />
            {trail.map((item, index) => (
              <span key={`${item}-${index}`} className="flex min-w-0 items-center gap-1.5">
                <ChevronRight className="size-3.5 opacity-50" />
                <span className={cn("truncate", index === trail.length - 1 && "font-medium text-foreground")}>
                  {item}
                </span>
              </span>
            ))}
          </div>
          <div className="ml-auto flex items-center gap-1">
            <Button variant="outline" size="sm" className="hidden gap-2 text-muted-foreground sm:inline-flex" onClick={() => setCommandOpen(true)}>
              <Search className="size-3.5" />
              <span>{tr("common.search")}</span>
              <kbd className="rounded border px-1 text-[10px] text-muted-foreground">Ctrl K</kbd>
            </Button>
            <Popover onOpenChange={(open) => (open ? void loadNotifications() : undefined)}>
              <PopoverTrigger asChild>
                <Button variant="ghost" size="icon" className="relative">
                  <Bell className="size-4" />
                  {unread ? (
                    <span className="absolute right-1.5 top-1.5 flex size-4 items-center justify-center rounded-full bg-destructive text-[9px] font-semibold text-destructive-foreground">
                      {unread > 9 ? "9+" : unread}
                    </span>
                  ) : null}
                </Button>
              </PopoverTrigger>
              <PopoverContent className="w-80 p-0">
                <div className="flex items-center justify-between border-b px-3 py-2">
                  <span className="text-sm font-medium">{tr("layout.notifications")}</span>
                  <Button variant="link" size="sm" disabled={!unread} onClick={() => void markAllRead()}>
                    {tr("notifications.markAllRead")}
                  </Button>
                </div>
                <div className="max-h-80 overflow-y-auto scrollbar-thin">
                  {notifications.length ? (
                    notifications.map((row) => (
                      <button
                        key={row.id}
                        type="button"
                        className={cn(
                          "block w-full border-b px-3 py-2 text-left transition-colors last:border-0 hover:bg-muted/60",
                          row.read_at_unix && "opacity-60",
                        )}
                        onClick={() => void openNotification(row)}
                      >
                        <div className="flex items-center justify-between gap-2">
                          <span className="text-sm font-medium">{row.title}</span>
                          <span className="text-[10px] text-muted-foreground">
                            {timeAgo(row.created_at_unix, locale)}
                          </span>
                        </div>
                        <p className="mt-0.5 text-xs text-muted-foreground">{row.body}</p>
                      </button>
                    ))
                  ) : (
                    <p className="px-3 py-8 text-center text-sm text-muted-foreground">{tr("notifications.empty")}</p>
                  )}
                </div>
              </PopoverContent>
            </Popover>
            <Tooltip content={themeMode === "dark" ? tr("theme.light") : tr("theme.dark")}>
              <Button variant="ghost" size="icon" onClick={cycleTheme}>
                {dark ? <Sun className="size-4" /> : <Moon className="size-4" />}
              </Button>
            </Tooltip>
            <Tooltip content={tr("layout.settings")}>
              <Button variant="ghost" size="icon" onClick={() => setSettingsOpen(true)}>
                <Settings2 className="size-4" />
              </Button>
            </Tooltip>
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
            <Separator orientation="vertical" className="mx-1 h-6" />
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <button type="button" className="flex items-center gap-2 rounded-full px-1.5 py-1 transition-colors hover:bg-accent">
                  <Avatar className="size-7">
                    <AvatarFallback>{(identity?.username ?? "U").slice(0, 1).toUpperCase()}</AvatarFallback>
                  </Avatar>
                  <span className="hidden text-sm font-medium sm:inline">{identity?.username}</span>
                </button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end" className="w-48">
                <DropdownMenuLabel>{identity?.username}</DropdownMenuLabel>
                <DropdownMenuSeparator />
                <DropdownMenuItem onClick={() => navigate("/profile")}>
                  <User className="size-4" /> {tr("layout.profile")}
                </DropdownMenuItem>
                <DropdownMenuItem
                  className="text-destructive focus:text-destructive"
                  onClick={() => {
                    void logout();
                    navigate("/login");
                  }}
                >
                  <LogOut className="size-4" /> {tr("auth.logout")}
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
        </header>

        <div className="sticky top-14 z-10 flex items-center gap-1 overflow-x-auto border-b border-border bg-background/70 px-2 py-1.5 backdrop-blur scrollbar-thin">
          {tabs.map((tab) => (
            <div
              key={tab.path}
              className={cn(
                "group flex shrink-0 items-center gap-1 rounded-md border px-2.5 py-1 text-xs transition-colors",
                tab.path === active
                  ? "border-border bg-card font-medium shadow-sm"
                  : "border-transparent text-muted-foreground hover:bg-muted/60",
              )}
            >
              <button type="button" onClick={() => openTab(tab.path)} className="flex items-center gap-1.5">
                {tab.path === home ? <Home className="size-3" /> : null}
                {tab.title}
              </button>
              {tab.closable ? (
                <button
                  type="button"
                  className="rounded p-0.5 text-muted-foreground opacity-0 transition-opacity hover:bg-muted group-hover:opacity-100"
                  onClick={(event) => {
                    event.stopPropagation();
                    closeTab(tab.path);
                  }}
                >
                  <X className="size-3" />
                </button>
              ) : null}
            </div>
          ))}
          {tabs.length ? (
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button variant="ghost" size="icon" className="size-6 shrink-0">
                  <ChevronDown className="size-3" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="start">
                <DropdownMenuItem onClick={() => closeOthers(active)}>{tr("common.closeOthers")}</DropdownMenuItem>
                <DropdownMenuItem onClick={closeAll}>{tr("common.closeAll")}</DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          ) : null}
        </div>

        <main className="flex-1 p-4 lg:p-6">
          <div className="mx-auto w-full max-w-[1600px]">
            {tabs.length ? (
              tabs.map((tab) => {
                const Comp = componentRegistry[tab.componentKey];
                return (
                  <div key={tab.path} className={cn(tab.path === active ? "block animate-in" : "hidden")}>
                    {Comp ? (
                      <Suspense fallback={<div className="flex justify-center py-24"><Loader2 className="size-6 animate-spin text-muted-foreground" /></div>}>
                        <Comp />
                      </Suspense>
                    ) : (
                      <p className="py-24 text-center text-sm text-muted-foreground">
                        {tr("common.unknownPage")} {tab.componentKey}
                      </p>
                    )}
                  </div>
                );
              })
            ) : (
              <div className="flex justify-center py-24">
                <Loader2 className="size-6 animate-spin text-muted-foreground" />
              </div>
            )}
          </div>
        </main>
      </div>

      <CommandPalette open={commandOpen} onOpenChange={setCommandOpen} items={flat ?? []} />
      <SettingsDialog open={settingsOpen} onOpenChange={setSettingsOpen} />
    </div>
  );
}

function CommandPalette({
  open,
  onOpenChange,
  items,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  items: MenuItem[];
}) {
  const { tr } = useAdmin();
  const navigate = useNavigate();
  const [query, setQuery] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (open) {
      setQuery("");
      window.setTimeout(() => inputRef.current?.focus(), 50);
    }
  }, [open]);

  const results = useMemo(() => {
    const needle = query.trim().toLowerCase();
    const list = [
      ...items.map((item) => ({ path: item.path, title: item.title, hint: item.componentKey })),
      { path: "/profile", title: tr("layout.profile"), hint: "profile" },
    ];
    return needle
      ? list.filter(
          (item) =>
            item.title.toLowerCase().includes(needle) ||
            item.path.toLowerCase().includes(needle) ||
            item.hint.toLowerCase().includes(needle),
        )
      : list;
  }, [items, query, tr]);

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent hideClose className="max-w-xl gap-2 p-2">
        <DialogHeader className="sr-only">
          <DialogTitle>{tr("common.search")}</DialogTitle>
        </DialogHeader>
        <div className="flex items-center gap-2 border-b px-2 py-1">
          <Search className="size-4 text-muted-foreground" />
          <Input
            ref={inputRef}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter" && results[0]) {
                navigate(results[0].path);
                onOpenChange(false);
              }
            }}
            placeholder={tr("common.searchPlaceholder")}
            className="h-9 border-0 bg-transparent shadow-none focus-visible:ring-0"
          />
          <kbd className="rounded border px-1.5 text-[10px] text-muted-foreground">Esc</kbd>
        </div>
        <div className="max-h-80 overflow-y-auto p-1 scrollbar-thin">
          {results.length ? (
            results.map((item) => (
              <button
                key={item.path}
                type="button"
                className="flex w-full items-center justify-between rounded-md px-3 py-2 text-left text-sm transition-colors hover:bg-accent"
                onClick={() => {
                  navigate(item.path);
                  onOpenChange(false);
                }}
              >
                <span className="flex items-center gap-2">
                  <Badge variant="secondary" className="font-mono text-[10px]">
                    {item.hint}
                  </Badge>
                  {item.title}
                </span>
                <code className="text-xs text-muted-foreground">{item.path}</code>
              </button>
            ))
          ) : (
            <p className="py-10 text-center text-sm text-muted-foreground">{tr("common.noData")}</p>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}

function SettingsDialog({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { tr, themeMode, setThemeMode, locale, setLocale, dark } = useAdmin();
  const modes: Array<{ value: ThemeMode; label: string }> = [
    { value: "light", label: tr("theme.light") },
    { value: "dark", label: tr("theme.dark") },
    { value: "system", label: tr("theme.system") },
  ];
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>{tr("theme.title")}</DialogTitle>
        </DialogHeader>
        <div className="space-y-5">
          <div className="space-y-2">
            <p className="text-sm font-medium">{tr("theme.mode")}</p>
            <div className="grid grid-cols-3 gap-2">
              {modes.map((mode) => (
                <Button
                  key={mode.value}
                  variant={themeMode === mode.value ? "default" : "outline"}
                  size="sm"
                  onClick={() => setThemeMode(mode.value)}
                >
                  {mode.label}
                </Button>
              ))}
            </div>
            <p className="text-xs text-muted-foreground">
              {dark ? tr("theme.dark") : tr("theme.light")} · {locale}
            </p>
          </div>
          <div className="space-y-2">
            <p className="text-sm font-medium">{tr("layout.language")}</p>
            <div className="grid grid-cols-2 gap-2">
              <Button variant={locale === "zh-CN" ? "default" : "outline"} size="sm" onClick={() => void setLocale("zh-CN")}>
                简体中文
              </Button>
              <Button variant={locale === "en-US" ? "default" : "outline"} size="sm" onClick={() => void setLocale("en-US")}>
                English
              </Button>
            </div>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}
