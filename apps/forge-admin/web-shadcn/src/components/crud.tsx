import {
  columnLabel,
  downloadBlob,
  editorLabel,
  fileToBase64,
  formatBytes,
  formatDateTime,
  formatNumber,
  formColumns,
  hasPermission,
  loadListViews,
  newIdempotencyKey,
  resourcePermissionPrefix,
  saveListViews,
  tableColumns,
  type ColumnDef,
  type CrudResource,
  type FieldEditor,
  type SelectOption,
} from "@forge/admin-core";
import {
  ChevronDown,
  ChevronRight,
  Columns3,
  Download,
  Eye,
  KeyRound,
  Loader2,
  Pencil,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  Trash2,
  Upload,
} from "lucide-react";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ChangeEvent,
  type ReactNode,
} from "react";
import { toast } from "sonner";
import { adminApi, client } from "../lib/api";
import { useAdmin } from "../lib/admin";
import { cn } from "../lib/utils";
import { useConfirm } from "./confirm";
import { PageHeader } from "./page";
import {
  Badge,
  Button,
  Checkbox,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
  EmptyState,
  Input,
  Label,
  Popover,
  PopoverContent,
  PopoverTrigger,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Separator,
  SheetContent,
  Skeleton,
  Switch,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
  Textarea,
} from "./ui";

type Row = Record<string, unknown>;
type Mode = "create" | "edit";

const optionCache = new Map<string, Promise<SelectOption[]>>();

function loadRelationOptions(editor: FieldEditor): Promise<SelectOption[]> {
  if (editor.type !== "asyncSelect" || !editor.endpoint) return Promise.resolve([]);
  const key = `${editor.endpoint}|${editor.labelField ?? ""}|${editor.valueField ?? "id"}`;
  let pending = optionCache.get(key);
  if (!pending) {
    pending = client.get<{ data: unknown[] }>(`${editor.endpoint}?_limit=200`).then((body) =>
      (body.data ?? []).map((item) => {
        if (typeof item === "string") return { label: item, value: item };
        const row = item as Row;
        const value = editor.valueField ? row[editor.valueField] : row.id;
        const label = editor.labelField ? row[editor.labelField] : value;
        return {
          value: (value ?? "") as string | number,
          label: label == null ? String(value ?? "") : String(label),
        };
      }),
    );
    pending.catch(() => optionCache.delete(key));
    optionCache.set(key, pending);
  }
  return pending;
}

function clearOptionCache() {
  optionCache.clear();
}

function selectOptions(editor: FieldEditor | undefined): SelectOption[] {
  return editor?.type === "select" || editor?.type === "tags" ? (editor.options ?? []) : [];
}

function statusBadge(
  column: ColumnDef,
  raw: unknown,
  tr: (key: string) => string,
): ReactNode {
  const option = selectOptions(column.editor).find((item) => String(item.value) === String(raw));
  const label = option ? editorLabel(option, tr) : String(raw);
  const variant =
    raw === "active" || raw === "menu"
      ? "success"
      : raw === "disabled" || raw === "button"
        ? "destructive"
        : raw === "dir"
          ? "warning"
          : "default";
  return <Badge variant={variant}>{label}</Badge>;
}

function renderCell(
  column: ColumnDef,
  row: Row,
  tr: (key: string) => string,
  locale: "zh-CN" | "en-US",
  relations?: Map<string, string>,
): ReactNode {
  const value = column.display ? column.display(row) : row[column.key];
  if (value === null || value === undefined || value === "") {
    return <span className="text-muted-foreground">-</span>;
  }
  switch (column.format) {
    case "status":
      return statusBadge(column, value, tr);
    case "boolean":
      return value ? <Badge variant="success">{tr("common.yes")}</Badge> : <Badge variant="secondary">{tr("common.no")}</Badge>;
    case "password":
      return "••••••••";
    case "number":
      return formatNumber(Number(value), locale);
    case "datetime":
      return formatDateTime(value as string | number, locale);
    case "unix":
      return formatDateTime(Number(value), locale);
    case "bytes":
      return formatBytes(Number(value));
    case "json":
      return <code className="rounded bg-muted px-1.5 py-0.5 text-xs">{JSON.stringify(value)}</code>;
    case "tags":
    case "array": {
      const list = Array.isArray(value) ? value : [value];
      return (
        <div className="flex flex-wrap gap-1">
          {list.map((item) => {
            const id = String(item);
            return (
              <Badge key={id} variant="secondary" className="font-normal">
                {relations?.get(id) ?? id}
              </Badge>
            );
          })}
        </div>
      );
    }
    default:
      if (relations && !Array.isArray(value)) {
        const label = relations.get(String(value));
        if (label) return label;
      }
      return Array.isArray(value) ? value.join(", ") : String(value);
  }
}

function buildTree(rows: Row[], idField: string, parentField: string): Row[] {
  const byId = new Map<string, Row>();
  for (const row of rows) byId.set(String(row[idField]), { ...row });
  const roots: Row[] = [];
  for (const row of byId.values()) {
    const parentId = row[parentField] == null ? null : String(row[parentField]);
    const parent = parentId ? byId.get(parentId) : undefined;
    if (parent && parent !== row) {
      const children = (parent.children as Row[] | undefined) ?? [];
      children.push(row);
      parent.children = children;
    } else {
      roots.push(row);
    }
  }
  const sortRows = (list: Row[]) => {
    list.sort((a, b) => Number(a.sort ?? 0) - Number(b.sort ?? 0));
    for (const row of list) if (row.children) sortRows(row.children as Row[]);
  };
  sortRows(roots);
  return roots;
}

function flattenTree(
  nodes: Row[],
  idField: string,
  expanded: Set<string>,
  depth = 0,
  out: Array<Row & { __depth: number; __hasChildren: boolean }> = [],
) {
  for (const node of nodes) {
    const children = (node.children as Row[] | undefined) ?? [];
    out.push({ ...node, __depth: depth, __hasChildren: children.length > 0 });
    if (children.length && expanded.has(String(node[idField]))) {
      flattenTree(children, idField, expanded, depth + 1, out);
    }
  }
  return out;
}

/* ---------------- fields ---------------- */

function useOptions(editor: FieldEditor | undefined): SelectOption[] {
  const [options, setOptions] = useState<SelectOption[]>([]);
  useEffect(() => {
    if (!editor || editor.type !== "asyncSelect") {
      setOptions(selectOptions(editor));
      return;
    }
    let cancelled = false;
    void loadRelationOptions(editor)
      .then((next) => {
        if (!cancelled) setOptions(next);
      })
      .catch(() => {
        if (!cancelled) setOptions([]);
      });
    return () => {
      cancelled = true;
    };
  }, [editor]);
  return options;
}

function SingleSelect({
  editor,
  value,
  onChange,
  tr,
}: {
  editor: FieldEditor;
  value: unknown;
  onChange: (value: unknown) => void;
  tr: (key: string) => string;
}) {
  const options = useOptions(editor);
  return (
    <Select
      value={value === undefined || value === null || value === "" ? "__none" : String(value)}
      onValueChange={(next) => onChange(next === "__none" ? undefined : next)}
    >
      <SelectTrigger>
        <SelectValue placeholder={tr("common.select")} />
      </SelectTrigger>
      <SelectContent>
        <SelectItem value="__none">—</SelectItem>
        {options.map((option) => (
          <SelectItem key={String(option.value)} value={String(option.value)}>
            {option.labelKey ? tr(option.labelKey) : (option.label ?? String(option.value))}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}

function MultiSelect({
  options,
  value,
  onChange,
  placeholder,
}: {
  options: SelectOption[];
  value: string[];
  onChange: (value: string[]) => void;
  placeholder: string;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const labels = new Map(options.map((option) => [String(option.value), option.label ?? String(option.value)]));
  const filtered = query
    ? options.filter((option) => String(labels.get(String(option.value))).toLowerCase().includes(query.toLowerCase()))
    : options;

  const toggle = (id: string) => {
    onChange(value.includes(id) ? value.filter((item) => item !== id) : [...value, id]);
  };

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button variant="outline" className="w-full justify-between font-normal">
          <span className={cn("truncate", !value.length && "text-muted-foreground")}>
            {value.length ? value.map((id) => labels.get(id) ?? id).join(", ") : placeholder}
          </span>
          <ChevronDown className="size-4 opacity-60" />
        </Button>
      </PopoverTrigger>
      <PopoverContent className="w-[340px] p-2">
        <Input
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          placeholder={placeholder}
          className="mb-2 h-8"
        />
        <div className="max-h-64 space-y-1 overflow-y-auto scrollbar-thin">
          {filtered.length ? (
            filtered.map((option) => {
              const id = String(option.value);
              return (
                <label
                  key={id}
                  className="flex cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-sm hover:bg-accent"
                >
                  <Checkbox checked={value.includes(id)} onCheckedChange={() => toggle(id)} />
                  <span className="truncate">{option.labelKey ? option.labelKey : (option.label ?? id)}</span>
                </label>
              );
            })
          ) : (
            <p className="px-2 py-4 text-center text-xs text-muted-foreground">—</p>
          )}
        </div>
      </PopoverContent>
    </Popover>
  );
}

function PermissionCodesField({
  value,
  onChange,
}: {
  value: string[];
  onChange: (value: string[]) => void;
}) {
  const { tr } = useAdmin();
  const [codes, setCodes] = useState<SelectOption[]>([]);
  useEffect(() => {
    void client
      .get<{ data: string[] }>("/admin/permission-codes")
      .then((body) => setCodes((body.data ?? []).map((code) => ({ value: code, label: code }))))
      .catch(() => setCodes([]));
  }, []);
  return (
    <MultiSelect options={codes} value={value} onChange={onChange} placeholder={tr("roles.permissionHint")} />
  );
}

type MenuRow = {
  id: string;
  parent_id?: string | null;
  title: string;
  title_i18n?: Record<string, string> | null;
  sort?: number;
};

type MenuNode = MenuRow & { children: MenuNode[] };

function buildMenuNodes(rows: MenuRow[]): MenuNode[] {
  const byId = new Map<string, MenuNode>();
  for (const row of rows) byId.set(row.id, { ...row, children: [] });
  const roots: MenuNode[] = [];
  for (const node of byId.values()) {
    const parent = node.parent_id ? byId.get(node.parent_id) : undefined;
    if (parent && parent !== node) parent.children.push(node);
    else roots.push(node);
  }
  const sortNodes = (list: MenuNode[]) => {
    list.sort((a, b) => Number(a.sort ?? 0) - Number(b.sort ?? 0));
    for (const node of list) sortNodes(node.children);
  };
  sortNodes(roots);
  return roots;
}

function MenuTreeField({ value, onChange }: { value: string[]; onChange: (value: string[]) => void }) {
  const { locale } = useAdmin();
  const [rows, setRows] = useState<MenuRow[]>([]);
  useEffect(() => {
    void client
      .get<{ data: MenuRow[] }>("/admin/menus?_limit=200")
      .then((body) => setRows(body.data ?? []))
      .catch(() => setRows([]));
  }, []);
  const tree = useMemo(() => buildMenuNodes(rows), [rows]);

  const descendantIds = (node: MenuNode): string[] => [
    node.id,
    ...node.children.flatMap((child) => descendantIds(child)),
  ];

  const toggle = (node: MenuNode) => {
    const ids = descendantIds(node);
    const allChecked = ids.every((id) => value.includes(id));
    onChange(allChecked ? value.filter((id) => !ids.includes(id)) : [...new Set([...value, ...ids])]);
  };

  const renderNode = (node: MenuNode, depth: number): ReactNode => (
    <div key={node.id}>
      <label
        className="flex cursor-pointer items-center gap-2 rounded-md px-2 py-1 text-sm hover:bg-accent"
        style={{ paddingLeft: 8 + depth * 16 }}
      >
        <Checkbox checked={value.includes(node.id)} onCheckedChange={() => toggle(node)} />
        <span className="truncate">{node.title_i18n?.[locale] ?? node.title}</span>
      </label>
      {node.children.map((child) => renderNode(child, depth + 1))}
    </div>
  );

  return (
    <div className="max-h-64 overflow-y-auto rounded-lg border bg-muted/30 p-1 scrollbar-thin">
      {tree.map((node) => renderNode(node, 0))}
    </div>
  );
}

function FieldControl({
  column,
  value,
  onChange,
}: {
  column: ColumnDef;
  value: unknown;
  onChange: (value: unknown) => void;
}) {
  const { tr } = useAdmin();
  const editor = column.editor ?? ({ type: "text" } as const);
  switch (editor.type) {
    case "password":
      return (
        <Input
          type="password"
          value={(value as string) ?? ""}
          onChange={(event) => onChange(event.target.value)}
          placeholder={tr("users.passwordRule")}
          autoComplete="new-password"
        />
      );
    case "textarea":
      return (
        <Textarea
          value={(value as string) ?? ""}
          onChange={(event) => onChange(event.target.value)}
          rows={editor.rows ?? 3}
        />
      );
    case "number":
      return (
        <Input
          type="number"
          value={value === undefined || value === null ? "" : String(value)}
          onChange={(event) => onChange(event.target.value === "" ? undefined : Number(event.target.value))}
        />
      );
    case "switch":
      return <Switch checked={Boolean(value)} onCheckedChange={(checked) => onChange(checked)} />;
    case "select":
      return <SingleSelect editor={editor} value={value} onChange={onChange} tr={tr} />;
    case "asyncSelect": {
      if (editor.multiple) {
        return (
          <AsyncMultiSelect editor={editor} value={Array.isArray(value) ? value.map(String) : []} onChange={onChange} />
        );
      }
      return <SingleSelect editor={editor} value={value} onChange={onChange} tr={tr} />;
    }
    case "tags":
      return (
        <MultiSelect
          options={editor.options ?? []}
          value={Array.isArray(value) ? value.map(String) : []}
          onChange={onChange}
          placeholder={tr("common.select")}
        />
      );
    case "permissionCodes":
      return <PermissionCodesField value={Array.isArray(value) ? value.map(String) : []} onChange={onChange} />;
    case "menuTree":
      return <MenuTreeField value={Array.isArray(value) ? value.map(String) : []} onChange={onChange} />;
    default:
      return (
        <Input value={(value as string) ?? ""} onChange={(event) => onChange(event.target.value)} />
      );
  }
}

function AsyncMultiSelect({
  editor,
  value,
  onChange,
}: {
  editor: FieldEditor;
  value: string[];
  onChange: (value: string[]) => void;
}) {
  const { tr } = useAdmin();
  const options = useOptions(editor);
  return <MultiSelect options={options} value={value} onChange={onChange} placeholder={tr("common.select")} />;
}

/* ---------------- main CRUD ---------------- */

export type CrudProps = {
  resource: CrudResource;
  tree?: boolean;
  parentField?: string;
  description?: string;
};

export function CrudPage({ resource, tree = false, parentField = "parent_id", description }: CrudProps) {
  const { tr, locale, identity, permissions } = useAdmin();
  const confirm = useConfirm();
  const resourceName = resource.listPath.replace(/^\/admin\//, "").split(/[/?]/)[0] ?? resource.listPath;
  const prefix = resourcePermissionPrefix(resourceName);
  const allowCreate = hasPermission(permissions, prefix, "create");
  const allowEdit = hasPermission(permissions, prefix, "update");
  const allowDelete = hasPermission(permissions, prefix, "delete");

  const [rows, setRows] = useState<Row[]>([]);
  const [total, setTotal] = useState(0);
  const [loading, setLoading] = useState(true);
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(resource.pageSize);
  const [query, setQuery] = useState("");
  const [appliedQuery, setAppliedQuery] = useState("");
  const [sort, setSort] = useState<{ field: string; desc: boolean } | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [relations, setRelations] = useState<Record<string, Map<string, string>>>({});
  const [form, setForm] = useState<{ open: boolean; mode: Mode; row?: Row; extra?: Row }>({ open: false, mode: "create" });
  const [values, setValues] = useState<Row>({});
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [saving, setSaving] = useState(false);
  const [passwordRow, setPasswordRow] = useState<Row | null>(null);
  const [password, setPassword] = useState("");
  const [recycle, setRecycle] = useState<{ open: boolean; loading: boolean; rows: Row[] }>({
    open: false,
    loading: false,
    rows: [],
  });
  const [saveViewOpen, setSaveViewOpen] = useState(false);
  const [viewName, setViewName] = useState("");
  const fileRef = useRef<HTMLInputElement>(null);

  const columns = useMemo(() => tableColumns(resource), [resource]);
  const viewKey = identity?.id ? `${identity.id}:${resource.listPath}` : resource.listPath;
  const [views, setViews] = useState(() => loadListViews(viewKey, columns.map((column) => column.key)));
  useEffect(() => setViews(loadListViews(viewKey, columns.map((column) => column.key))), [viewKey, columns]);
  const visibleColumns = columns.filter((column) => views.visible.includes(column.key));
  const [columnsOpen, setColumnsOpen] = useState(false);

  const persistViews = (visible: string[], nextViews = views.views) => {
    const next = { visible, views: nextViews };
    setViews(next);
    saveListViews(viewKey, next);
  };

  useEffect(() => {
    let cancelled = false;
    const entries = columns.filter((column) => column.editor?.type === "asyncSelect" && !column.hideInTable);
    void Promise.all(
      entries.map(async (column) => {
        const options = await loadRelationOptions(column.editor!).catch(() => []);
        return [
          column.key,
          new Map(options.map((option) => [String(option.value), option.label ?? String(option.value)])),
        ] as const;
      }),
    ).then((pairs) => {
      if (!cancelled) setRelations(Object.fromEntries(pairs));
    });
    return () => {
      cancelled = true;
    };
  }, [columns]);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      if (tree) {
        const body = await client.get<{ data: Row[] }>(`${resource.listPath}?_limit=200`);
        let list = body.data ?? [];
        if (appliedQuery) {
          const needle = appliedQuery.toLowerCase();
          list = list.filter((row) =>
            columns.some((column) => String(row[column.key] ?? "").toLowerCase().includes(needle)),
          );
          setRows(list);
          setTotal(list.length);
        } else {
          const built = buildTree(list, resource.idField, parentField);
          if (!expanded.size) {
            const first = new Set<string>();
            for (const node of built) first.add(String(node[resource.idField]));
            setExpanded(first);
          }
          const flat = flattenTree(built, resource.idField, expanded.size ? expanded : new Set(built.map((row) => String(row[resource.idField]))));
          setRows(flat);
          setTotal(list.length);
        }
      } else {
        const body = await adminApi.listResource(resource, {
          start: (page - 1) * pageSize,
          limit: pageSize,
          q: appliedQuery || undefined,
          sort: sort?.field,
          order: sort?.desc ? "desc" : "asc",
        });
        setRows(body.data ?? []);
        setTotal(body.total ?? 0);
      }
    } catch (error) {
      toast.error((error as Error).message);
      setRows([]);
      setTotal(0);
    } finally {
      setLoading(false);
    }
  }, [resource, tree, appliedQuery, columns, parentField, expanded, page, pageSize, sort]);

  useEffect(() => {
    void load();
  }, [load]);

  const openCreate = (extra?: Row) => {
    setValues({ ...(resource.initialValues ?? {}), ...(extra ?? {}) });
    setErrors({});
    setForm({ open: true, mode: "create", extra });
  };

  const openEdit = (row: Row) => {
    const prepared = resource.prepareInitial ? resource.prepareInitial({ ...row }) : { ...row };
    setValues({ ...(resource.initialValues ?? {}), ...prepared });
    setErrors({});
    setForm({ open: true, mode: "edit", row });
  };

  const submit = async () => {
    const nextErrors: Record<string, string> = {};
    for (const column of formColumns(resource, form.mode)) {
      if (column.required) {
        const value = values[column.key];
        if (value === undefined || value === null || value === "") {
          nextErrors[column.key] = tr("auth.passwordRequired");
        }
      }
      if (column.editor?.type === "password" && form.mode === "create" && values[column.key]) {
        if (String(values[column.key]).length < 8) nextErrors[column.key] = tr("users.passwordRule");
      }
    }
    setErrors(nextErrors);
    if (Object.keys(nextErrors).length) return;

    const payload = { ...values };
    if (resource.capabilities.versionField && form.row) {
      payload[resource.capabilities.versionField] = form.row[resource.capabilities.versionField];
    }
    const body = resource.toBody ? resource.toBody(payload, { mode: form.mode, row: form.row }) : payload;
    const key = newIdempotencyKey();
    setSaving(true);
    try {
      if (form.mode === "edit" && form.row) {
        await client.put(
          `${resource.writePath}/${encodeURIComponent(String(form.row[resource.idField]))}`,
          body,
          { idempotencyKey: key },
        );
      } else {
        await client.post(resource.writePath, body, { idempotencyKey: key });
      }
      toast.success(tr("common.saved"));
      clearOptionCache();
      setForm((previous) => ({ ...previous, open: false }));
      await load();
    } catch (error) {
      const code = (error as { code?: string }).code;
      if (code === "conflict" && resource.key === "system.users") {
        toast.error(tr("users.usernameExists"));
      } else {
        toast.error((error as Error).message);
      }
      if (code === "conflict") await load();
    } finally {
      setSaving(false);
    }
  };

  const removeRow = async (row: Row) => {
    const ok = await confirm({
      title: tr("common.confirmDelete"),
      confirmText: tr("common.delete"),
      danger: true,
    });
    if (!ok) return;
    try {
      await client.del(`${resource.writePath}/${encodeURIComponent(String(row[resource.idField]))}`);
      toast.success(tr("common.deleted"));
      await load();
    } catch (error) {
      toast.error((error as Error).message);
    }
  };

  const resetPassword = async () => {
    if (!passwordRow) return;
    if (password.length < 8) {
      toast.error(tr("users.passwordRule"));
      return;
    }
    try {
      await adminApi.resetPassword(resource, String(passwordRow[resource.idField]), password);
      toast.success(tr("users.resetDone"));
      setPasswordRow(null);
      setPassword("");
    } catch (error) {
      toast.error((error as Error).message);
    }
  };

  const exportXlsx = async () => {
    try {
      downloadBlob(await adminApi.exportXlsx(resource, {}, appliedQuery || undefined), `${resource.key}.xlsx`);
    } catch (error) {
      toast.error((error as Error).message);
    }
  };

  const importXlsx = async (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    event.target.value = "";
    if (!file) return;
    try {
      const result = await adminApi.importXlsx(resource, await fileToBase64(file));
      if (result.failed.length) {
        toast.warning(
          tr("common.importPartial", {
            created: result.created,
            failed: result.failed.length,
            row: result.failed[0].row,
            error: result.failed[0].error,
          }),
        );
      } else {
        toast.success(tr("common.imported", { created: result.created }));
      }
      await load();
    } catch (error) {
      toast.error((error as Error).message);
    }
  };

  const batchDelete = async () => {
    const ok = await confirm({
      title: tr("common.batchDeleteConfirm", { count: selected.length }),
      danger: true,
      confirmText: tr("common.delete"),
    });
    if (!ok) return;
    try {
      const result = await adminApi.batchDelete(resource, selected);
      if (result.failed.length) {
        toast.warning(tr("common.batchDeletePartial", { deleted: result.deleted, failed: result.failed.length }));
      } else {
        toast.success(tr("common.batchDeleted", { count: result.deleted }));
      }
      setSelected([]);
      await load();
    } catch (error) {
      toast.error((error as Error).message);
    }
  };

  const loadRecycle = async () => {
    setRecycle({ open: true, loading: true, rows: [] });
    try {
      const body = await adminApi.recycle(resource);
      setRecycle({ open: true, loading: false, rows: body.data ?? [] });
    } catch (error) {
      toast.error((error as Error).message);
      setRecycle({ open: false, loading: false, rows: [] });
    }
  };

  const toggleSort = (field: string) => {
    setSort((previous) =>
      previous?.field === field ? (previous.desc ? null : { field, desc: true }) : { field, desc: false },
    );
    setPage(1);
  };

  const visibleIds = rows.map((row) => String(row[resource.idField]));
  const allSelected = visibleIds.length > 0 && visibleIds.every((id) => selected.includes(id));

  return (
    <div className="space-y-4">
      <PageHeader
        title={tr(resource.titleKey)}
        description={description}
        actions={
          <>
            {allowCreate ? (
              <Button onClick={() => openCreate()}>
                <Plus className="size-4" /> {tr("common.create")}
              </Button>
            ) : null}
          </>
        }
      />

      <div className="flex flex-wrap items-center gap-2">
        <div className="relative">
          <Search className="absolute left-2.5 top-2.5 size-4 text-muted-foreground" />
          <Input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter") {
                setAppliedQuery(query);
                setPage(1);
              }
            }}
            placeholder={tr("common.searchPlaceholder")}
            className="w-56 pl-8"
          />
        </div>
        <Button
          variant="secondary"
          onClick={() => {
            setAppliedQuery(query);
            setPage(1);
          }}
        >
          {tr("common.searchAction")}
        </Button>
        <Button variant="ghost" onClick={() => { setQuery(""); setAppliedQuery(""); setPage(1); }}>
          {tr("common.reset")}
        </Button>
        <Separator orientation="vertical" className="mx-1 h-6" />
        <Popover open={columnsOpen} onOpenChange={setColumnsOpen}>
          <PopoverTrigger asChild>
            <Button variant="outline" size="sm">
              <Columns3 className="size-4" /> {tr("listViews.columns")}
            </Button>
          </PopoverTrigger>
          <PopoverContent className="w-52 p-2">
            <div className="space-y-1">
              {columns.map((column) => {
                const checked = views.visible.includes(column.key);
                return (
                  <label key={column.key} className="flex cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-sm hover:bg-accent">
                    <Checkbox
                      checked={checked}
                      disabled={checked && views.visible.length === 1}
                      onCheckedChange={() => {
                        const next = checked
                          ? views.visible.filter((key) => key !== column.key)
                          : columns.map((item) => item.key).filter((key) => key === column.key || views.visible.includes(key));
                        persistViews(next.length ? next : columns.map((item) => item.key));
                      }}
                    />
                    {columnLabel(column, tr)}
                  </label>
                );
              })}
            </div>
          </PopoverContent>
        </Popover>
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button variant="outline" size="sm">
              <Eye className="size-4" /> {tr("listViews.views")}
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="start">
            {views.views.length ? (
              <>
                {views.views.map((view) => (
                  <DropdownMenuItem
                    key={view.id}
                    onClick={() => persistViews(view.visible.length ? view.visible : columns.map((column) => column.key))}
                  >
                    {view.name}
                  </DropdownMenuItem>
                ))}
                <DropdownMenuSeparator />
              </>
            ) : null}
            <DropdownMenuItem onClick={() => { setViewName(""); setSaveViewOpen(true); }}>
              {tr("listViews.save")}
            </DropdownMenuItem>
            <DropdownMenuItem onClick={() => persistViews(columns.map((column) => column.key))}>
              {tr("listViews.reset")}
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
        <div className="ml-auto flex flex-wrap items-center gap-2">
          <Button variant="ghost" size="icon" onClick={() => void load()}>
            <RefreshCw className={cn("size-4", loading && "animate-spin")} />
          </Button>
          {resource.capabilities.excel ? (
            <Button variant="outline" size="sm" onClick={() => void exportXlsx()}>
              <Download className="size-4" /> {tr("common.exportXlsx")}
            </Button>
          ) : null}
          {resource.capabilities.excel && allowCreate ? (
            <>
              <input ref={fileRef} type="file" accept=".xlsx" className="hidden" onChange={(event) => void importXlsx(event)} />
              <Button variant="outline" size="sm" onClick={() => fileRef.current?.click()}>
                <Upload className="size-4" /> {tr("common.importXlsx")}
              </Button>
            </>
          ) : null}
          {resource.capabilities.softDelete && allowDelete ? (
            <Button variant="outline" size="sm" onClick={() => void loadRecycle()}>
              <RotateCcw className="size-4" /> {tr("common.recycle")}
            </Button>
          ) : null}
          {resource.capabilities.batchDelete && allowDelete && selected.length ? (
            <Button variant="destructive" size="sm" onClick={() => void batchDelete()}>
              <Trash2 className="size-4" /> {tr("common.batchDelete", { count: selected.length })}
            </Button>
          ) : null}
        </div>
      </div>

      <div className="overflow-hidden rounded-xl border bg-card shadow-sm">
        <Table>
          <TableHeader>
            <TableRow className="bg-muted/40 hover:bg-muted/40">
              {resource.capabilities.batchDelete ? (
                <TableHead className="w-10">
                  <Checkbox
                    checked={allSelected}
                    onCheckedChange={(checked) =>
                      setSelected(checked ? [...new Set([...selected, ...visibleIds])] : selected.filter((id) => !visibleIds.includes(id)))
                    }
                  />
                </TableHead>
              ) : null}
              {visibleColumns.map((column) => (
                <TableHead key={column.key} style={{ width: column.width }}>
                  <button
                    type="button"
                    className="inline-flex items-center gap-1"
                    onClick={() => !tree && toggleSort(column.key)}
                  >
                    {columnLabel(column, tr)}
                    {!tree ? (
                      <ChevronDown
                        className={cn(
                          "size-3 transition-transform",
                          sort?.field === column.key ? (sort.desc ? "rotate-180 opacity-100" : "opacity-100") : "opacity-30",
                        )}
                      />
                    ) : null}
                  </button>
                </TableHead>
              ))}
              <TableHead className="w-44 text-right">{tr("common.operations")}</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {loading ? (
              Array.from({ length: 4 }).map((_, index) => (
                <TableRow key={`skeleton-${index}`}>
                  <TableCell colSpan={visibleColumns.length + 2}>
                    <Skeleton className="h-6 w-full" />
                  </TableCell>
                </TableRow>
              ))
            ) : rows.length ? (
              rows.map((row) => {
                const id = String(row[resource.idField]);
                const depth = Number(row.__depth ?? 0);
                const hasChildren = Boolean(row.__hasChildren);
                return (
                  <TableRow key={id}>
                    {resource.capabilities.batchDelete ? (
                      <TableCell>
                        <Checkbox
                          checked={selected.includes(id)}
                          onCheckedChange={(checked) =>
                            setSelected((previous) => (checked ? [...previous, id] : previous.filter((item) => item !== id)))
                          }
                        />
                      </TableCell>
                    ) : null}
                    {visibleColumns.map((column, index) => (
                      <TableCell key={column.key} className="max-w-[320px] truncate">
                        {index === 0 && tree ? (
                          <span className="flex items-center gap-1" style={{ paddingLeft: depth * 16 }}>
                            {hasChildren ? (
                              <button
                                type="button"
                                className="rounded p-0.5 hover:bg-accent"
                                onClick={() =>
                                  setExpanded((previous) => {
                                    const next = new Set(previous);
                                    if (next.has(id)) next.delete(id);
                                    else next.add(id);
                                    return next;
                                  })
                                }
                              >
                                {expanded.has(id) ? <ChevronDown className="size-3.5" /> : <ChevronRight className="size-3.5" />}
                              </button>
                            ) : (
                              <span className="w-4" />
                            )}
                            {renderCell(column, row, tr, locale, relations[column.key])}
                          </span>
                        ) : (
                          renderCell(column, row, tr, locale, relations[column.key])
                        )}
                      </TableCell>
                    ))}
                    <TableCell className="text-right">
                      <div className="flex justify-end gap-1">
                        {tree && allowCreate ? (
                          <Button
                            variant="ghost"
                            size="icon"
                            className="size-7"
                            title={tr("menus.addChild")}
                            onClick={() => openCreate({ [parentField]: row[resource.idField] })}
                          >
                            <Plus className="size-3.5" />
                          </Button>
                        ) : null}
                        {allowEdit ? (
                          <Button variant="ghost" size="icon" className="size-7" title={tr("common.edit")} onClick={() => openEdit(row)}>
                            <Pencil className="size-3.5" />
                          </Button>
                        ) : null}
                        {resource.resetPasswordPath && allowEdit ? (
                          <Button
                            variant="ghost"
                            size="icon"
                            className="size-7"
                            title={tr("users.resetPassword")}
                            onClick={() => {
                              setPassword("");
                              setPasswordRow(row);
                            }}
                          >
                            <KeyRound className="size-3.5" />
                          </Button>
                        ) : null}
                        {allowDelete ? (
                          <Button
                            variant="ghost"
                            size="icon"
                            className="size-7 text-destructive hover:text-destructive"
                            title={tr("common.delete")}
                            onClick={() => void removeRow(row)}
                          >
                            <Trash2 className="size-3.5" />
                          </Button>
                        ) : null}
                      </div>
                    </TableCell>
                  </TableRow>
                );
              })
            ) : (
              <TableRow>
                <TableCell colSpan={visibleColumns.length + 2}>
                  <EmptyState title={tr("common.noData")} />
                </TableCell>
              </TableRow>
            )}
          </TableBody>
        </Table>
        {!tree ? (
          <div className="flex flex-wrap items-center justify-between gap-2 border-t px-4 py-3 text-xs text-muted-foreground">
            <span>{tr("common.total", { total })}</span>
            <div className="flex items-center gap-2">
              <Select value={String(pageSize)} onValueChange={(value) => { setPageSize(Number(value)); setPage(1); }}>
                <SelectTrigger className="h-7 w-24 text-xs">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {[10, 20, 50, 100].map((size) => (
                    <SelectItem key={size} value={String(size)}>
                      {size} {tr("common.perPage")}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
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
        ) : null}
      </div>

      {/* create / edit sheet */}
      <Dialog open={form.open} onOpenChange={(open) => setForm((previous) => ({ ...previous, open }))}>
        <SheetContent className="max-w-xl">
          <div className="border-b px-6 py-4">
            <h2 className="text-lg font-semibold">
              {form.mode === "edit" ? tr("common.edit") : tr("common.create")} · {tr(resource.titleKey)}
            </h2>
          </div>
          <div className="flex-1 overflow-y-auto px-6 py-5 scrollbar-thin">
            <div className="grid gap-4 sm:grid-cols-2">
              {formColumns(resource, form.mode).map((column) => (
                <div
                  key={column.key}
                  className={cn(
                    "space-y-1.5",
                    (column.editor?.type === "menuTree" || column.editor?.type === "textarea") && "sm:col-span-2",
                  )}
                >
                  <Label>
                    {columnLabel(column, tr)}
                    {column.required ? <span className="ml-0.5 text-destructive">*</span> : null}
                  </Label>
                  <FieldControl
                    column={column}
                    value={values[column.key]}
                    onChange={(next) => setValues((previous) => ({ ...previous, [column.key]: next }))}
                  />
                  {errors[column.key] ? <p className="text-xs text-destructive">{errors[column.key]}</p> : null}
                </div>
              ))}
            </div>
          </div>
          <div className="flex justify-end gap-2 border-t px-6 py-4">
            <Button variant="outline" onClick={() => setForm((previous) => ({ ...previous, open: false }))}>
              {tr("common.cancel")}
            </Button>
            <Button disabled={saving} onClick={() => void submit()}>
              {saving ? <Loader2 className="size-4 animate-spin" /> : null}
              {tr("common.save")}
            </Button>
          </div>
        </SheetContent>
      </Dialog>

      {/* reset password */}
      <Dialog open={Boolean(passwordRow)} onOpenChange={(open) => (!open ? setPasswordRow(null) : null)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{tr("users.resetTitle", { name: String(passwordRow?.username ?? "") })}</DialogTitle>
            <DialogDescription>{tr("users.resetHint")}</DialogDescription>
          </DialogHeader>
          <div className="space-y-1.5">
            <Label>{tr("auth.newPassword")}</Label>
            <Input type="password" value={password} onChange={(event) => setPassword(event.target.value)} />
          </div>
          <DialogFooter>
            <Button variant="outline" onClick={() => setPasswordRow(null)}>
              {tr("common.cancel")}
            </Button>
            <Button onClick={() => void resetPassword()}>{tr("users.resetPassword")}</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* recycle */}
      <Dialog open={recycle.open} onOpenChange={(open) => setRecycle((previous) => ({ ...previous, open }))}>
        <DialogContent className="max-w-3xl">
          <DialogHeader>
            <DialogTitle>{tr("common.recycle")}</DialogTitle>
          </DialogHeader>
          <div className="max-h-[60vh] overflow-y-auto scrollbar-thin">
            <Table>
              <TableHeader>
                <TableRow>
                  {columns.slice(0, 4).map((column) => (
                    <TableHead key={column.key}>{columnLabel(column, tr)}</TableHead>
                  ))}
                  <TableHead className="text-right">{tr("common.operations")}</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {recycle.loading ? (
                  <TableRow>
                    <TableCell colSpan={columns.slice(0, 4).length + 1}>
                      <Skeleton className="h-6 w-full" />
                    </TableCell>
                  </TableRow>
                ) : recycle.rows.length ? (
                  recycle.rows.map((row) => {
                    const id = String(row[resource.idField]);
                    return (
                      <TableRow key={id}>
                        {columns.slice(0, 4).map((column) => (
                          <TableCell key={column.key}>{renderCell(column, row, tr, locale, relations[column.key])}</TableCell>
                        ))}
                        <TableCell className="text-right">
                          <div className="flex justify-end gap-1">
                            <Button
                              variant="ghost"
                              size="sm"
                              onClick={() =>
                                void client
                                  .post(`${resource.writePath}/recycle/${encodeURIComponent(id)}/restore`)
                                  .then(() => {
                                    toast.success(tr("common.restored"));
                                    void loadRecycle();
                                    void load();
                                  })
                                  .catch((error: Error) => toast.error(error.message))
                              }
                            >
                              {tr("common.restore")}
                            </Button>
                            <Button
                              variant="ghost"
                              size="sm"
                              className="text-destructive hover:text-destructive"
                              onClick={async () => {
                                const ok = await confirm({ title: tr("common.purgeConfirm"), danger: true });
                                if (!ok) return;
                                await client
                                  .del(`${resource.writePath}/recycle/${encodeURIComponent(id)}`)
                                  .then(() => {
                                    toast.success(tr("common.purged"));
                                    void loadRecycle();
                                  })
                                  .catch((error: Error) => toast.error(error.message));
                              }}
                            >
                              {tr("common.purge")}
                            </Button>
                          </div>
                        </TableCell>
                      </TableRow>
                    );
                  })
                ) : (
                  <TableRow>
                    <TableCell colSpan={columns.slice(0, 4).length + 1}>
                      <EmptyState title={tr("common.recycleEmpty")} />
                    </TableCell>
                  </TableRow>
                )}
              </TableBody>
            </Table>
          </div>
        </DialogContent>
      </Dialog>

      {/* save view */}
      <Dialog open={saveViewOpen} onOpenChange={setSaveViewOpen}>
        <DialogContent className="max-w-sm">
          <DialogHeader>
            <DialogTitle>{tr("listViews.saveTitle")}</DialogTitle>
          </DialogHeader>
          <Input
            value={viewName}
            onChange={(event) => setViewName(event.target.value)}
            placeholder={tr("listViews.namePlaceholder")}
          />
          <DialogFooter>
            <Button variant="outline" onClick={() => setSaveViewOpen(false)}>
              {tr("common.cancel")}
            </Button>
            <Button
              onClick={() => {
                if (!viewName.trim()) return;
                persistViews(
                  views.visible,
                  [...views.views.filter((view) => view.name !== viewName.trim()), { id: `${Date.now()}`, name: viewName.trim(), visible: views.visible }],
                );
                setSaveViewOpen(false);
                toast.success(tr("listViews.saved"));
              }}
            >
              {tr("common.save")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
