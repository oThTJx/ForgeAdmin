import { buildMenuTree, type MenuNode, type MenuTreeNode } from "@/admin/menu/model";
import {
  HolderOutlined,
  PlusOutlined,
  EditOutlined,
  DeleteOutlined,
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
import { App, Button, Space, Switch, Table, Tag, Tooltip } from "antd";
import type { ColumnsType } from "antd/es/table";
import { useMemo, useState, type CSSProperties, type Key } from "react";
import { useTranslation } from "react-i18next";
import { MenuIcon } from "../../components/icon";
import { menuNodeToWrite, siblingIds } from "./menu-admin-model";
import { useMenuMutations } from "./use-menus-admin";

type Row = MenuTreeNode & { children?: Row[] };

function SortableHandle({ id }: { id: string }) {
  const { attributes, listeners, setNodeRef, transform, transition, isDragging } =
    useSortable({ id });
  const style: CSSProperties = {
    transform: CSS.Transform.toString(transform),
    transition,
    cursor: "grab",
    opacity: isDragging ? 0.5 : 1,
  };
  return (
    <span ref={setNodeRef} style={style} {...attributes} {...listeners}>
      <HolderOutlined />
    </span>
  );
}

export type MenuTreeTableProps = {
  rows: MenuNode[];
  onCreate: (parentId?: string | null) => void;
  onEdit: (row: MenuNode) => void;
};

export function MenuTreeTable({ rows, onCreate, onEdit }: MenuTreeTableProps) {
  const { t } = useTranslation();
  const { modal } = App.useApp();
  const { save, remove, reorder } = useMenuMutations();
  const [expandedKeys, setExpandedKeys] = useState<Key[]>([]);
  const tree = useMemo(() => buildMenuTree(rows) as Row[], [rows]);
  const sensors = useSensors(useSensor(PointerSensor, { activationConstraint: { distance: 6 } }));

  const flatById = useMemo(() => new Map(rows.map((row) => [row.id, row])), [rows]);

  const toggleField = async (row: MenuNode, field: "enabled" | "visible", checked: boolean) => {
    const body = menuNodeToWrite({ ...row, [field]: checked });
    await save.mutateAsync({ id: row.id, body });
  };

  const onDragEnd = (event: DragEndEvent) => {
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

  const columns: ColumnsType<Row> = [
    {
      title: "",
      width: 36,
      render: (_, row) => <SortableHandle id={row.id} />,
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
      width: 90,
      render: (type: string) =>
        type === "dir"
          ? t("menus.dir")
          : type === "link"
            ? t("menus.link", { defaultValue: "Link" })
            : t("menus.menu"),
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

  return (
    <div>
      <Space style={{ marginBottom: 12 }}>
        <Button type="primary" icon={<PlusOutlined />} onClick={() => onCreate(null)}>
          {t("common.create")}
        </Button>
        <Button
          onClick={() =>
            setExpandedKeys(
              expandedKeys.length > 0 ? [] : rows.map((row) => row.id),
            )
          }
        >
          {expandedKeys.length > 0 ? t("menus.collapseAll") : t("menus.expandAll")}
        </Button>
      </Space>
      <DndContext sensors={sensors} collisionDetection={closestCenter} onDragEnd={onDragEnd}>
        <SortableContext items={sortableIds} strategy={verticalListSortingStrategy}>
          <Table<Row>
            rowKey="id"
            size="middle"
            pagination={false}
            columns={columns}
            dataSource={tree}
            expandable={{
              expandedRowKeys: expandedKeys,
              onExpandedRowsChange: (keys) => setExpandedKeys([...keys]),
            }}
          />
        </SortableContext>
      </DndContext>
    </div>
  );
}
