import { Button, Checkbox, Drawer, Input, Space, Tree, Typography } from "antd";
import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { AdminState } from "@/ui/AdminState";

export type PickerOption = { value: string; label: string };

export type DeptNode = {
  id: string;
  parent_id?: string | null;
  name: string;
  children: DeptNode[];
};

type Props = {
  open: boolean;
  kind: "users" | "roles" | "depts";
  title: string;
  value: string[];
  users: PickerOption[];
  roles: PickerOption[];
  depts: DeptNode[];
  onSearchUsers: (term: string) => void;
  onCancel: () => void;
  onConfirm: (ids: string[]) => void;
};

function filterOptions(options: PickerOption[], term: string) {
  const needle = term.trim().toLowerCase();
  if (!needle) return options;
  return options.filter(
    (option) =>
      option.label.toLowerCase().includes(needle) || option.value.includes(needle),
  );
}

export function AudiencePickerDialog({
  open,
  kind,
  title,
  value,
  users,
  roles,
  depts,
  onSearchUsers,
  onCancel,
  onConfirm,
}: Props) {
  const { t } = useTranslation();
  const [selected, setSelected] = useState<string[]>([]);
  const [term, setTerm] = useState("");
  const searchRef = useRef(onSearchUsers);
  searchRef.current = onSearchUsers;
  const valueRef = useRef(value);
  valueRef.current = value;
  const searchTimer = useRef<number | undefined>(undefined);
  const valueKey = value.join(",");

  // query-boundary-exception: picker option search is a command-style lookup.
  useEffect(() => {
    if (!open) return;
    setSelected(valueRef.current);
    setTerm("");
    if (kind === "users") searchRef.current("");
  }, [open, kind, valueKey]);

  useEffect(
    () => () => {
      if (searchTimer.current) window.clearTimeout(searchTimer.current);
    },
    [],
  );

  const visible = useMemo(() => {
    if (kind === "users") return filterOptions(users, term);
    if (kind === "roles") return filterOptions(roles, term);
    return [];
  }, [kind, roles, term, users]);

  const deptTreeData = useMemo(() => {
    type DeptTreeNode = { key: string; title: string; children: DeptTreeNode[] };
    const toNode = (node: DeptNode): DeptTreeNode => ({
      key: node.id,
      title: node.name,
      children: node.children.map(toNode),
    });
    return depts.map(toNode);
  }, [depts]);

  const toggle = (id: string, checked: boolean) => {
    setSelected((prev) =>
      checked ? Array.from(new Set([...prev, id])) : prev.filter((item) => item !== id),
    );
  };

  return (
    <Drawer
      open={open}
      size={DIALOG_WIDTHS.formDrawerWide}
      title={title}
      onClose={onCancel}
      footer={
        <Space style={{ display: "flex", justifyContent: "flex-end" }}>
          <Button onClick={onCancel}>{t("common.cancel")}</Button>
          <Button type="primary" onClick={() => onConfirm(selected)}>
            {t("common.confirm")}
          </Button>
        </Space>
      }
      forceRender
    >
      <div className="fa-audience-picker">
        {kind === "users" || kind === "roles" ? (
          <Input.Search
            allowClear
            placeholder={
              kind === "users"
                ? t("messaging.audienceUsersHint")
                : t("messaging.audienceRolesHint")
            }
            onChange={(event) => {
              const next = event.target.value;
              setTerm(next);
              if (kind === "users") {
                if (searchTimer.current) window.clearTimeout(searchTimer.current);
                searchTimer.current = window.setTimeout(
                  () => searchRef.current(next),
                  250,
                );
              }
            }}
          />
        ) : null}
        <div className="fa-audience-picker-list">
          {kind === "depts" ? (
            <Tree
              checkable
              defaultExpandAll
              motion={false}
              treeData={deptTreeData}
              checkedKeys={selected}
              onCheck={(keys) =>
                setSelected(Array.isArray(keys) ? (keys as string[]) : (keys.checked as string[]))
              }
            />
          ) : visible.length ? (
            <Checkbox.Group value={selected} className="fa-audience-picker-group">
              {visible.map((option) => (
                <Checkbox
                  key={option.value}
                  value={option.value}
                  onChange={(event) => toggle(option.value, event.target.checked)}
                >
                  <span className="fa-audience-picker-label">{option.label}</span>
                </Checkbox>
              ))}
            </Checkbox.Group>
          ) : (
            <AdminState title={t("common.noData")} />
          )}
        </div>
        <div className="fa-audience-picker-foot">
          <Typography.Text type="secondary">
            {t("messaging.audienceSelected", { count: selected.length })}
          </Typography.Text>
          <Space size={8}>
            <Typography.Link onClick={() => setSelected([])}>
              {t("messaging.audienceClear")}
            </Typography.Link>
          </Space>
        </div>
      </div>
    </Drawer>
  );
}
