import { buildMenuTree, type MenuNode, type MenuTreeNode } from "@/core/menu/model";
import {
  HolderOutlined,
  PlusOutlined,
  EditOutlined,
  DeleteOutlined,
  ReloadOutlined,
  RightOutlined,
  DownOutlined,
} from "@ant-design/icons";
import type { DragEndEvent, DragStartEvent } from "@dnd-kit/core";
import {
  DndContext,
  DragOverlay,
  PointerSensor,
  closestCenter,
  useSensor,
  useSensors,
} from "@dnd-kit/core";
import {
  SortableContext,
  useSortable,
  verticalListSortingStrategy,
} from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import { App, Button, Input, Space, Switch, Table, Tag, Tooltip } from "antd";
import type { ColumnsType } from "antd/es/table";
import {
  createContext,
  useCallback,
  useContext,
  useDeferredValue,
  useEffect,
  useMemo,
  useState,
  type CSSProperties,
  type HTMLAttributes,
  type Key,
} from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { AdminState } from "@/ui/AdminState";
import { MenuIcon } from "@/ui/icon";
import { filterMenuTree, menuNodeToWrite, siblingIds } from "./menu-admin-model";
import { useMenuMutations } from "./use-menus-admin";

type Row = MenuTreeNode & { children?: Row[] };

type RowDragContextValue = {
  setActivatorNodeRef?: (element: HTMLElement | null) => void;
  listeners?: ReturnType<typeof useSortable>["listeners"];
};

const RowDragContext = createContext<RowDragContextValue>({});
const MenuTreeDnDContext = createContext({ dragDisabled: false });
const MenuRowColumnCount = createContext(6);

function DragHandle() {
  const { t } = useTranslation();
  const { setActivatorNodeRef, listeners } = useContext(RowDragContext);
  const { dragDisabled } = useContext(MenuTreeDnDContext);
  return (
    <button
      type="button"
      className={`fa-menu-drag-handle${dragDisabled ? " is-disabled" : ""}`}
      ref={dragDisabled ? undefined : setActivatorNodeRef}
      title={dragDisabled ? t("menus.reorderDisabled") : t("menus.reorder")}
      aria-label={t("menus.reorder")}
      disabled={dragDisabled}
      {...(dragDisabled ? {} : listeners)}
    >
      <HolderOutlined />
    </button>
  );
}

function SortableBodyRow({
  children,
  ...props
}: HTMLAttributes<HTMLTableRowElement> & { "data-row-key"?: string }) {
  const id = String(props["data-row-key"] ?? "");
  const { dragDisabled } = useContext(MenuTreeDnDContext);
  const columnCount = useContext(MenuRowColumnCount);
  const {
    attributes,
    listeners,
    setNodeRef,
    setActivatorNodeRef,
    transform,
    transition,
    isDragging,
  } = useSortable({ id, disabled: !id || dragDisabled });
  const [element, setElement] = useState<HTMLTableRowElement | null>(null);
  // Expanding the whole forest mounts every row at once. Keep offscreen rows as
  // bare placeholders and mount their cells (switches, tooltips, buttons) only
  // once they approach the viewport, so "expand all" stays a short task.
  const [contentReady, setContentReady] = useState(false);

  const setRowRef = useCallback(
    (node: HTMLTableRowElement | null) => {
      setNodeRef(node);
      setElement(node);
    },
    [setNodeRef],
  );

  useEffect(() => {
    if (contentReady || !element) return;
    if (typeof IntersectionObserver === "undefined") {
      setContentReady(true);
      return;
    }
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          setContentReady(true);
          observer.disconnect();
        }
      },
      { rootMargin: "320px 0px" },
    );
    observer.observe(element);
    return () => observer.disconnect();
  }, [contentReady, element]);

  const style: CSSProperties = {
    ...props.style,
    transform: CSS.Translate.toString(transform),
    transition,
    ...(isDragging
      ? {
          position: "relative",
          zIndex: 20,
          opacity: 0.4,
        }
      : null),
  };

  return (
    <RowDragContext.Provider value={{ setActivatorNodeRef, listeners }}>
      <tr {...props} ref={setRowRef} style={style} {...attributes}>
        {contentReady ? (
          children
        ) : (
          <td className="fa-menu-row-deferred" colSpan={columnCount}>
            <span className="fa-menu-row-deferred-bar" aria-hidden />
          </td>
        )}
      </tr>
    </RowDragContext.Provider>
  );
}

export type MenuTreeTableProps = {
  rows: MenuNode[];
  refreshing?: boolean;
  onRefresh?: () => void;
  onCreate: (parentId?: string | null) => void;
  onEdit: (row: MenuNode) => void;
};

export function MenuTreeTable({
  rows,
  refreshing = false,
  onRefresh,
  onCreate,
  onEdit,
}: MenuTreeTableProps) {
  const { t } = useTranslation();
  const { modal } = App.useApp();
  const { save, remove, reorder } = useMenuMutations();
  const [expandedKeys, setExpandedKeys] = useState<Key[]>([]);
  const [query, setQuery] = useState("");
  // Debounce commits so rapid keystrokes coalesce; useDeferredValue then
  // lets React interrupt the expensive forest rebuild if the UI is busy.
  const [committedQuery, setCommittedQuery] = useState("");
  useEffect(() => {
    const handle = window.setTimeout(() => setCommittedQuery(query), 100);
    return () => window.clearTimeout(handle);
  }, [query]);
  const deferredQuery = useDeferredValue(committedQuery);
  const [activeId, setActiveId] = useState<string | null>(null);
  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 8 } }),
  );

  const fullTree = useMemo(() => buildMenuTree(rows) as Row[], [rows]);
  const filtered = useMemo(
    () => filterMenuTree(fullTree, deferredQuery),
    [fullTree, deferredQuery],
  );
  const tree = filtered.tree as Row[];
  const searching = deferredQuery.trim().length > 0;
  const expandKeySig = filtered.expandKeys.join("\0");

  // Depth is stable for the unfiltered forest; filtering only hides nodes.
  const depthById = useMemo(() => {
    const map = new Map<string, number>();
    const walk = (nodes: Row[], depth: number) => {
      for (const node of nodes) {
        map.set(node.id, depth);
        if (node.children?.length) walk(node.children as Row[], depth + 1);
      }
    };
    walk(fullTree, 0);
    return map;
  }, [fullTree]);

  const flatById = useMemo(() => new Map(rows.map((row) => [row.id, row])), [rows]);
  const activeRow = activeId ? flatById.get(activeId) ?? null : null;

  useEffect(() => {
    if (!searching) return;
    setExpandedKeys((previous) => {
      const next = filtered.expandKeys;
      if (
        previous.length === next.length &&
        previous.every((key, index) => key === next[index])
      ) {
        return previous;
      }
      return next;
    });
  }, [expandKeySig, filtered.expandKeys, searching]);

  const toggleField = useCallback(
    async (row: MenuNode, field: "enabled" | "visible", checked: boolean) => {
      const body = menuNodeToWrite({ ...row, [field]: checked });
      await save.mutateAsync({ id: row.id, body });
    },
    [save],
  );

  const toggleExpand = useCallback((row: Row) => {
    setExpandedKeys((keys) =>
      keys.includes(row.id) ? keys.filter((key) => key !== row.id) : [...keys, row.id],
    );
  }, []);

  const onDragStart = (event: DragStartEvent) => {
    if (searching) return;
    setActiveId(String(event.active.id));
  };

  const onDragCancel = () => setActiveId(null);

  const onDragEnd = (event: DragEndEvent) => {
    setActiveId(null);
    if (searching) return;
    const activeDragId = String(event.active.id);
    const overId = event.over ? String(event.over.id) : null;
    if (!overId || activeDragId === overId) return;
    const active = flatById.get(activeDragId);
    const over = flatById.get(overId);
    if (!active || !over) return;
    if ((active.parent_id ?? null) !== (over.parent_id ?? null)) {
      modal.warning({
        title: t("menus.reorderSameParent", {
          defaultValue: "Only siblings can be reordered",
        }),
      });
      return;
    }
    const parentId = active.parent_id ?? null;
    const ordered = siblingIds(rows, parentId).filter((id) => id !== activeDragId);
    const insertAt = ordered.indexOf(overId);
    if (insertAt < 0) return;
    ordered.splice(insertAt, 0, activeDragId);
    void reorder.mutateAsync({ parent_id: parentId, ordered_ids: ordered });
  };

  const typeTag = useCallback(
    (type: string) => {
      if (type === "dir") return <Tag color="blue">{t("menus.dir")}</Tag>;
      if (type === "link")
        return <Tag color="purple">{t("menus.link", { defaultValue: "Link" })}</Tag>;
      if (type === "button")
        return <Tag color="gold">{t("menus.button", { defaultValue: "Button" })}</Tag>;
      return <Tag>{t("menus.menu")}</Tag>;
    },
    [t],
  );

  const columns: ColumnsType<Row> = useMemo(
    () => [
      {
        title: t("menus.titleLabel"),
        dataIndex: "title",
        className: "fa-menu-title-col",
        render: (title: string, row) => {
          const depth = depthById.get(row.id) ?? 0;
          const hasChildren = Boolean(row.children?.length);
          const expanded = expandedKeys.includes(row.id);
          return (
            <div className="fa-menu-title-cell">
              <DragHandle />
              <div
                className="fa-menu-title-body"
                style={{ paddingInlineStart: depth * 20 }}
              >
                {hasChildren ? (
                  <button
                    type="button"
                    className={`fa-menu-expand-btn${expanded ? " is-expanded" : ""}`}
                    aria-label={expanded ? t("menus.collapseRow") : t("menus.expandRow")}
                    aria-expanded={expanded}
                    onClick={(event) => {
                      event.stopPropagation();
                      toggleExpand(row);
                    }}
                  >
                    {expanded ? <DownOutlined /> : <RightOutlined />}
                  </button>
                ) : (
                  <span className="fa-menu-expand-spacer" aria-hidden />
                )}
                <span className="fa-menu-title-main">
                  <MenuIcon icon={row.icon} width={16} height={16} />
                  <span className="fa-menu-title-text">{title}</span>
                  {row.owner_id ? (
                    <Tag>{t("menus.builtin", { defaultValue: "Built-in" })}</Tag>
                  ) : null}
                </span>
              </div>
            </div>
          );
        },
      },
      {
        title: t("menus.type"),
        dataIndex: "menu_type",
        width: 100,
        render: (type: string) => typeTag(type),
      },
      {
        title: t("menus.path"),
        dataIndex: "path",
        ellipsis: true,
        render: (path: string | null | undefined) => path || "—",
      },
      {
        title: t("common.enabled"),
        dataIndex: "enabled",
        width: 80,
        render: (enabled: boolean | undefined, row) => (
          <Switch
            size="small"
            checked={enabled !== false}
            loading={save.isPending}
            onChange={(checked) => void toggleField(row, "enabled", checked)}
          />
        ),
      },
      {
        title: t("menus.visible"),
        dataIndex: "visible",
        width: 80,
        render: (visible: boolean | undefined, row) => (
          <Switch
            size="small"
            checked={visible !== false}
            loading={save.isPending}
            onChange={(checked) => void toggleField(row, "visible", checked)}
          />
        ),
      },
      {
        title: t("common.operations"),
        width: 140,
        render: (_, row) => {
          const builtin = Boolean(row.owner_id);
          // Mirrors the server's parent rules: links and buttons are leaves,
          // pages only accept button children.
          const canHaveChildren =
            row.menu_type === "dir" || row.menu_type === "menu";
          return (
            <Space size={4}>
              {canHaveChildren ? (
                <Tooltip title={t("menus.addChild")}>
                  <Button
                    type="text"
                    size="small"
                    aria-label={t("menus.addChild")}
                    icon={<PlusOutlined />}
                    onClick={() => onCreate(row.id)}
                  />
                </Tooltip>
              ) : null}
              <Tooltip title={t("common.edit")}>
                <Button
                  type="text"
                  size="small"
                  icon={<EditOutlined />}
                  onClick={() => onEdit(row)}
                />
              </Tooltip>
              <Tooltip
                title={
                  builtin
                    ? t("menus.builtinDeleteBlocked", {
                        defaultValue: "Module-owned menus cannot be deleted here",
                      })
                    : t("common.delete")
                }
              >
                <Button
                  type="text"
                  size="small"
                  danger
                  disabled={builtin}
                  icon={<DeleteOutlined />}
                  onClick={() => {
                    modal.confirm({
                      title: t("common.confirmDelete"),
                      okText: t("common.delete"),
                      okButtonProps: { danger: true },
                      onOk: () => remove.mutateAsync(row.id),
                    });
                  }}
                />
              </Tooltip>
            </Space>
          );
        },
      },
    ],
    [
      depthById,
      expandedKeys,
      modal,
      onCreate,
      onEdit,
      remove,
      save.isPending,
      t,
      toggleExpand,
      toggleField,
      typeTag,
    ],
  );

  const sortableIds = useMemo(() => rows.map((row) => row.id), [rows]);
  const expandTargetKeys = useMemo(() => {
    if (!searching) return rows.map((row) => row.id);
    const keys: string[] = [];
    const walk = (nodes: Row[]) => {
      for (const node of nodes) {
        if (node.children?.length) {
          keys.push(node.id);
          walk(node.children as Row[]);
        }
      }
    };
    walk(tree);
    return keys;
  }, [rows, searching, tree]);

  return (
    <div className="fa-card fa-table-card">
      <div
        style={{
          display: "flex",
          flexWrap: "wrap",
          alignItems: "center",
          justifyContent: "space-between",
          gap: 12,
          marginBottom: 12,
          width: "100%",
        }}
      >
        <div className="fa-protable-toolbar-start">
          <Button type="primary" icon={<PlusOutlined />} onClick={() => onCreate(null)}>
            {t("common.create")}
          </Button>
          <Button
            onClick={() =>
              setExpandedKeys(expandedKeys.length > 0 ? [] : expandTargetKeys)
            }
          >
            {expandedKeys.length > 0 ? t("menus.collapseAll") : t("menus.expandAll")}
          </Button>
        </div>
        <Space wrap style={{ marginInlineStart: "auto" }}>
          <Input.Search
            allowClear
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onSearch={setQuery}
            placeholder={t("menus.searchPlaceholder")}
            style={{ width: 240 }}
          />
          {onRefresh ? (
            <Button
              icon={<ReloadOutlined />}
              loading={refreshing}
              onClick={onRefresh}
            >
              {t("common.refresh")}
            </Button>
          ) : null}
        </Space>
      </div>
      <MenuTreeDnDContext.Provider value={{ dragDisabled: searching }}>
        <DndContext
          sensors={sensors}
          collisionDetection={closestCenter}
          onDragStart={onDragStart}
          onDragCancel={onDragCancel}
          onDragEnd={onDragEnd}
        >
          <SortableContext items={sortableIds} strategy={verticalListSortingStrategy}>
            <MenuRowColumnCount.Provider value={columns.length}>
              <Table<Row>
                className="fa-protable fa-menu-tree-table"
                rowKey="id"
                size="middle"
                pagination={false}
                columns={columns}
                dataSource={tree}
                components={{
                  body: {
                    row: SortableBodyRow,
                  },
                }}
                onRow={(record) =>
                  ({
                    className:
                      activeId === record.id ? "fa-menu-row is-dragging" : "fa-menu-row",
                  }) as HTMLAttributes<HTMLElement>
                }
                expandable={{
                  showExpandColumn: false,
                  expandedRowKeys: expandedKeys,
                  onExpandedRowsChange: (keys) => setExpandedKeys([...keys]),
                }}
                locale={{
                  emptyText: searching ? (
                    <AdminState
                      title={t("states.noRecordsTitle")}
                      description={t("menus.emptySearchBody")}
                    />
                  ) : (
                    <AdminState
                      title={t("menus.emptyTitle")}
                      description={t("menus.emptyBody")}
                      action={
                        <Button
                          type="primary"
                          icon={<PlusOutlined />}
                          onClick={() => onCreate(null)}
                        >
                          {t("common.create")}
                        </Button>
                      }
                    />
                  ),
                }}
              />
            </MenuRowColumnCount.Provider>
          </SortableContext>
          {createPortal(
            <DragOverlay
              dropAnimation={{ duration: 160, easing: "cubic-bezier(0.16, 1, 0.3, 1)" }}
            >
              {activeRow ? (
                <div className="fa-menu-drag-preview" aria-hidden>
                  <HolderOutlined />
                  <MenuIcon icon={activeRow.icon} width={16} height={16} />
                  <span>{activeRow.title}</span>
                </div>
              ) : null}
            </DragOverlay>,
            document.body,
          )}
        </DndContext>
      </MenuTreeDnDContext.Provider>
    </div>
  );
}
