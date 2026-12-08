import type { MenuNode } from "@/admin/menu/model";
import { shellManifest } from "../../shell/manifest";
import {
  Drawer,
  Form,
  Input,
  InputNumber,
  Select,
  Space,
  Switch,
  Button,
  Alert,
} from "antd";
import { useEffect, useMemo } from "react";
import { useTranslation } from "react-i18next";
import { IconPicker } from "../../components/icon-picker";
import {
  dirTreeOptions,
  emptyDraft,
  menuDraftToWrite,
  menuNodeToDraft,
  validateMenuDraft,
  type MenuDraft,
} from "./menu-admin-model";
import { useMenuMutations } from "./use-menus-admin";

export type MenuFormDrawerProps = {
  open: boolean;
  rows: MenuNode[];
  editing: MenuNode | null;
  parentId?: string | null;
  onClose: () => void;
};

export function MenuFormDrawer({
  open,
  rows,
  editing,
  parentId,
  onClose,
}: MenuFormDrawerProps) {
  const { t } = useTranslation();
  const [form] = Form.useForm<MenuDraft>();
  const { save } = useMenuMutations();
  const menuType = Form.useWatch("menu_type", form) ?? "menu";
  const hasChildren = Boolean(
    editing && rows.some((row) => row.parent_id === editing.id),
  );

  useEffect(() => {
    if (!open) return;
    form.setFieldsValue(
      editing ? menuNodeToDraft(editing) : emptyDraft(parentId),
    );
  }, [editing, form, open, parentId]);

  const parentOptions = useMemo(
    () => dirTreeOptions(rows, editing?.id),
    [editing?.id, rows],
  );

  const onTypeChange = (next: MenuDraft["menu_type"]) => {
    const patch: Partial<MenuDraft> = { menu_type: next };
    if (next === "dir") {
      Object.assign(patch, {
        path: null,
        component_key: null,
        link_url: null,
        iframe: false,
        query_params: [],
        redirect: null,
      });
    }
    if (next === "menu") {
      Object.assign(patch, { link_url: null, iframe: false });
    }
    if (next === "link") {
      Object.assign(patch, { component_key: null, redirect: null });
    }
    form.setFieldsValue(patch);
  };

  const submit = async () => {
    const values = await form.validateFields();
    const codes = validateMenuDraft(editing?.id, values, rows);
    if (codes.length) {
      form.setFields([
        {
          name: "title",
          errors: codes.map((code) => t(`menus.errors.${code}`, { defaultValue: code })),
        },
      ]);
      return;
    }
    const body = menuDraftToWrite(values, editing?.title_i18n);
    await save.mutateAsync({ id: editing?.id, body });
    onClose();
  };

  return (
    <Drawer
      title={editing ? t("common.edit") : t("common.create")}
      open={open}
      onClose={onClose}
      width={640}
      forceRender
      destroyOnClose={false}
      extra={
        <Space>
          <Button onClick={onClose}>{t("common.cancel")}</Button>
          <Button type="primary" loading={save.isPending} onClick={() => void submit()}>
            {t("common.save")}
          </Button>
        </Space>
      }
    >
      {editing?.owner_id ? (
        <Alert
          type="info"
          showIcon
          style={{ marginBottom: 16 }}
          message={t("menus.builtinHint", {
            defaultValue: "Module-owned menu; seed sync may refresh fields unless admin-edited.",
          })}
        />
      ) : null}
      <Form form={form} layout="vertical" initialValues={emptyDraft()}>
        <Form.Item name="parent_id" label={t("menus.parent")}>
          <Select
            allowClear
            showSearch
            optionFilterProp="label"
            options={parentOptions}
            placeholder={t("common.select")}
          />
        </Form.Item>
        <Form.Item
          name="title"
          label={t("menus.titleLabel")}
          rules={[{ required: true, message: t("common.required") }]}
        >
          <Input maxLength={64} />
        </Form.Item>
        <Form.Item name="title_i18n_en" label={t("menus.englishTitle")}>
          <Input maxLength={64} />
        </Form.Item>
        <Form.Item name="menu_type" label={t("menus.type")}>
          <Select
            disabled={hasChildren}
            onChange={onTypeChange}
            options={[
              { value: "dir", label: t("menus.dir") },
              { value: "menu", label: t("menus.menu") },
              { value: "link", label: t("menus.link", { defaultValue: "Link" }) },
            ]}
          />
        </Form.Item>
        <Form.Item name="icon" label={t("menus.icon", { defaultValue: "Icon" })}>
          <IconPicker />
        </Form.Item>
        {menuType !== "dir" ? (
          <Form.Item name="path" label={t("menus.path")}>
            <Input placeholder="/path" />
          </Form.Item>
        ) : null}
        {menuType === "menu" ? (
          <>
            <Form.Item name="component_key" label={t("menus.componentKey")}>
              <Select
                allowClear
                showSearch
                optionFilterProp="label"
                options={[...shellManifest.componentKeys].sort().map((key) => ({
                  value: key,
                  label: key,
                }))}
                placeholder={t("menus.componentKeyHint")}
              />
            </Form.Item>
            <Form.Item
              name="redirect"
              label={t("menus.redirect", { defaultValue: "Redirect" })}
            >
              <Input placeholder="/other" />
            </Form.Item>
          </>
        ) : null}
        {menuType === "link" ? (
          <>
            <Form.Item
              name="link_url"
              label={t("menus.linkUrl", { defaultValue: "URL" })}
              rules={[{ required: true, message: t("common.required") }]}
            >
              <Input placeholder="https://" />
            </Form.Item>
            <Form.Item
              name="iframe"
              label={t("menus.iframe", { defaultValue: "Iframe" })}
              valuePropName="checked"
            >
              <Switch />
            </Form.Item>
          </>
        ) : null}
        <Form.Item name="permission" label={t("menus.permission")}>
          <Input />
        </Form.Item>
        <Form.Item
          name="active_path"
          label={t("menus.activePath", { defaultValue: "Active path" })}
        >
          <Input placeholder="/highlight" />
        </Form.Item>
        <Form.Item name="sort" label={t("menus.sort")}>
          <InputNumber min={0} style={{ width: "100%" }} />
        </Form.Item>
        <Space size="large" wrap>
          <Form.Item name="enabled" label={t("common.enabled")} valuePropName="checked">
            <Switch />
          </Form.Item>
          <Form.Item name="visible" label={t("menus.visible")} valuePropName="checked">
            <Switch />
          </Form.Item>
          <Form.Item
            name="keep_alive"
            label={t("menus.keepAlive", { defaultValue: "Keep alive" })}
            valuePropName="checked"
          >
            <Switch />
          </Form.Item>
          <Form.Item
            name="fixed_tab"
            label={t("menus.fixedTab", { defaultValue: "Fixed tab" })}
            valuePropName="checked"
          >
            <Switch />
          </Form.Item>
          <Form.Item
            name="hide_tab"
            label={t("menus.hideTab", { defaultValue: "Hide tab" })}
            valuePropName="checked"
          >
            <Switch />
          </Form.Item>
          <Form.Item
            name="always_show"
            label={t("menus.alwaysShow", { defaultValue: "Always show" })}
            valuePropName="checked"
          >
            <Switch />
          </Form.Item>
        </Space>
        <Form.Item
          name="description"
          label={t("menus.description", { defaultValue: "Description" })}
        >
          <Input.TextArea rows={2} maxLength={200} />
        </Form.Item>
      </Form>
    </Drawer>
  );
}
