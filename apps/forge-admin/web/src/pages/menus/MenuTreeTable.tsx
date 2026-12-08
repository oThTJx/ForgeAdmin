import { buildMenuTree, type MenuNode, type MenuTreeNode } from "@/admin/menu/model";
import {
  HolderOutlined,
  PlusOutlined,
  EditOutlined,
  DeleteOutlined,
  ReloadOutlined,
} from "@ant-design/icons";
import type { DragEndEvent } from "@dnd-kit/core";
import {
  DndContext,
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
import { useEffect, useMemo, useState, type CSSProperties, type Key } from "react";
import { useTranslation } from "react-i18next";
import { AdminState } from "../../components/AdminState";
import { MenuIcon } from "../../components/icon";
import { filterMenuTree, menuNodeToWrite, siblingIds } from "./menu-admin-model";
import { useMenuMutations } from "./use-menus-admin";

type Row = MenuTreeNode & { children?: Row[] };

function SortableHandle({ id, disabled }: { id: string; disabled?: boolean }) {
  const { attributes, listeners, setNodeRef, transform, transition, isDragging } =
    useSortable({ id, disabled });
  const style: CSSProperties = {
    transform: CSS.Transform.toString(transform),
    transition,
    cursor: disabled ? "not-allowed" : "grab",
    opacity: disabled ? 0.35 : isDragging ? 0.5 : 1,
  };
  return (
    <span
      ref={setNodeRef}
      style={style}
      {...(disabled ? {} : attributes)}
      {...(disabled ? {} : listeners)}
    >
      <HolderOutlined />
    </span>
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
  const sensors = useSensors(useSensor(PointerSensor, { activationConstraint: { distance: 6 } }));

  const fullTree = useMemo(() => buildMenuTree(rows) as Row[], [rows]);
  const filtered = useMemo(() => filterMenuTree(fullTree, query), [fullTree, query]);
  const tree = filtered.tree as Row[];
  const searching = query.trim().length > 0;

  useEffect(() => {
    if (!searching) return;
    setExpandedKeys(filtered.expandKeys);
  }, [filtered.expandKeys, searching]);

  const flatById = useMemo(() => new Map(rows.map((row) => [row.id, row])), [rows]);

  const toggleField = async (row: MenuNode, field: "enabled" | "visible", checked: boolean) => {
    const body = menuNodeToWrite({ ...row, [field]: checked });
    await save.mutateAsync({ id: row.id, body });
  };

  const onDragEnd = (event: DragEndEvent) => {
    if (searching) return;
    const activeId = String(event.active.id);
    const overId = event.over ? String(event.over.id) : null;
    if (!overId || activeId === overId) return;
    const active = flatById.get(activeId);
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
    const ordered = siblingIds(rows, parentId).filter((id) => id !== activeId);
    const insertAt = ordered.indexOf(overId);
    if (insertAt < 0) return;
    ordered.splice(insertAt, 0, activeId);
    void reorder.mutateAsync({ parent_id: parentId, ordered_ids: ordered });
  };

  const typeTag = (type: string) => {
    if (type === "dir") return <Tag color="blue">{t("menus.dir")}</Tag>;
    if (type === "link") return <Tag color="purple">{t("menus.link", { defaultValue: "Link" })}</Tag>;
    return <Tag>{t("menus.menu")}</Tag>;
  };

  const columns: ColumnsType<Row> = [
    {
      title: "",
      width: 36,
      render: (_, row) => <SortableHandle id={row.id} disabled={searching} />,
    },
    {
      title: t("menus.titleLabel"),
      dataIndex: "title",
      render: (title: string, row) => (
        <Space>
          <MenuIcon icon={row.icon} width={16} height={16} />
          <span>{title}</span>
          {row.owner_id ? (
            <Tag>{t("menus.builtin", { defaultValue: "Built-in" })}</Tag>
          ) : null}
        </Space>
      ),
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
      width: 180,
      render: (_, row) => {
        const builtin = Boolean(row.owner_id);
        return (
          <Space size={4}>
            <Tooltip title={t("menus.addChild")}>
              <Button
                type="text"
                size="small"
                icon={<PlusOutlined />}
                onClick={() => onCreate(row.id)}
              />
            </Tooltip>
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
  ];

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
      <DndContext sensors={sensors} collisionDetection={closestCenter} onDragEnd={onDragEnd}>
        <SortableContext items={sortableIds} strategy={verticalListSortingStrategy}>
          <Table<Row>
            className="fa-protable"
            rowKey="id"
            size="middle"
            pagination={false}
            columns={columns}
            dataSource={tree}
            expandable={{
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
                    <Button type="primary" icon={<PlusOutlined />} onClick={() => onCreate(null)}>
                      {t("common.create")}
                    </Button>
                  }
                />
              ),
            }}
          />
        </SortableContext>
      </DndContext>
    </div>
  );
}
