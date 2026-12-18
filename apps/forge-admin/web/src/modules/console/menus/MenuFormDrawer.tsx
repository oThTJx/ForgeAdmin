import type { MenuNode } from "@/core/menu/model";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import {
  Form,
  Input,
  InputNumber,
  Select,
  Space,
  Switch,
  Button,
  Alert,
  Typography,
} from "antd";
import { useEffect, useMemo, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { IconPicker } from "@/ui/icon-picker";
import { OverlayShell, useCompactLayout } from "@/ui/compact";
import { shellManifest } from "@/runtime/manifest";
import {
  dirTreeOptions,
  emptyDraft,
  menuDraftToWrite,
  menuFieldForCode,
  menuNodeToDraft,
  validateMenuDraft,
  type MenuDraft,
  type MenuFieldCode,
} from "./menu-admin-model";
import { useMenuMutations } from "./use-menus-admin";

export type MenuFormDrawerProps = {
  open: boolean;
  rows: MenuNode[];
  editing: MenuNode | null;
  parentId?: string | null;
  onClose: () => void;
};

function FormSection({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="fa-form-span" style={{ marginBottom: 8 }}>
      <Typography.Text strong style={{ display: "block", marginBottom: 8 }}>
        {title}
      </Typography.Text>
      <div className="fa-form-grid">{children}</div>
    </div>
  );
}

export function MenuFormDrawer({
  open,
  rows,
  editing,
  parentId,
  onClose,
}: MenuFormDrawerProps) {
  const { t } = useTranslation();
  const { compact } = useCompactLayout();
  const [form] = Form.useForm<MenuDraft>();
  const { save } = useMenuMutations();
  const menuType = Form.useWatch("menu_type", form) ?? "menu";
  const iframe = Boolean(Form.useWatch("iframe", form));
  const supportsTabControls =
    menuType === "menu" || (menuType === "link" && iframe);
  const hasChildren = Boolean(
    editing && rows.some((row) => row.parent_id === editing.id),
  );
  // A page (`menu`) may only own button children, so a create started from its
  // row is fixed to the button type; links/buttons cannot parent at all.
  const parentIsPage =
    !editing && Boolean(parentId) &&
    rows.some((row) => row.id === parentId && row.menu_type === "menu");

  useEffect(() => {
    if (!open) return;
    if (editing) {
      form.setFieldsValue(menuNodeToDraft(editing));
      return;
    }
    const draft = emptyDraft(parentId);
    if (parentIsPage) {
      Object.assign(draft, {
        menu_type: "button",
        visible: false,
        keep_alive: false,
        always_show: false,
      });
    }
    form.setFieldsValue(draft);
  }, [editing, form, open, parentId, parentIsPage]);

  const parentOptions = useMemo(
    () => dirTreeOptions(rows, editing?.id, menuType === "button"),
    [editing?.id, menuType, rows],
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
        active_path: null,
        keep_alive: true,
        fixed_tab: false,
        hide_tab: false,
      });
    }
    if (next === "menu") {
      Object.assign(patch, {
        link_url: null,
        iframe: false,
        always_show: true,
      });
    }
    if (next === "link") {
      Object.assign(patch, {
        component_key: null,
        redirect: null,
        always_show: true,
        active_path: null,
        fixed_tab: false,
        hide_tab: false,
        keep_alive: true,
      });
    }
    if (next === "button") {
      // Buttons are grant targets: no route, no tab, never visible in navigation.
      Object.assign(patch, {
        path: null,
        component_key: null,
        redirect: null,
        link_url: null,
        active_path: null,
        iframe: false,
        query_params: [],
        visible: false,
        keep_alive: false,
        fixed_tab: false,
        hide_tab: false,
        badge_dot: false,
        badge_text: null,
      });
    }
    form.setFieldsValue(patch);
  };

  const VALIDATION_FIELDS: Array<keyof MenuDraft> = [
    "parent_id",
    "title",
    "menu_type",
    "path",
    "component_key",
    "link_url",
    "sort",
    "fixed_tab",
    "hide_tab",
    "description",
    "query_params",
  ];

  const applyFieldErrors = (codes: MenuFieldCode[]) => {
    const byField = new Map<string, string[]>();
    for (const code of codes) {
      const field = String(menuFieldForCode(code));
      const message = t(`menus.errors.${code}`, { defaultValue: code });
      const list = byField.get(field) ?? [];
      list.push(message);
      byField.set(field, list);
    }
    form.setFields([
      ...VALIDATION_FIELDS.map((name) => ({
        name,
        errors: byField.get(String(name)) ?? [],
      })),
      ...[...byField.entries()]
        .filter(([name]) => !VALIDATION_FIELDS.includes(name as keyof MenuDraft))
        .map(([name, errors]) => ({
          name: name as keyof MenuDraft,
          errors,
        })),
    ]);
  };

  const submit = async () => {
    const values = await form.validateFields();
    const codes = validateMenuDraft(editing?.id, values, rows);
    if (codes.length) {
      applyFieldErrors(codes);
      return;
    }
    form.setFields(VALIDATION_FIELDS.map((name) => ({ name, errors: [] })));
    const body = menuDraftToWrite(values, editing?.title_i18n);
    await save.mutateAsync({ id: editing?.id, body });
    onClose();
  };

  return (
    <OverlayShell
      compact={compact}
      kind="form"
      open={open}
      onClose={onClose}
      width={DIALOG_WIDTHS.formDrawerWide}
      forceRender
      title={editing ? t("common.edit") : t("common.create")}
      footer={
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
          title={t("menus.builtinHint", {
            defaultValue: "Module-owned menu; seed sync may refresh fields unless admin-edited.",
          })}
        />
      ) : null}
      <Form form={form} layout="vertical" initialValues={emptyDraft()} requiredMark="optional">
        <Form.Item name="surface" hidden>
          <Input />
        </Form.Item>
        <FormSection title={t("menus.sectionBasic")}>
          <Form.Item name="parent_id" label={t("menus.parent")} className="fa-form-span">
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
                ...(parentIsPage
                  ? []
                  : [
                      { value: "dir", label: t("menus.dir") },
                      { value: "menu", label: t("menus.menu") },
                      { value: "link", label: t("menus.link", { defaultValue: "Link" }) },
                    ]),
                { value: "button", label: t("menus.button", { defaultValue: "Button" }) },
              ]}
            />
          </Form.Item>
          {menuType !== "button" ? (
            <Form.Item name="icon" label={t("menus.icon", { defaultValue: "Icon" })}>
              <IconPicker />
            </Form.Item>
          ) : null}
        </FormSection>

        {menuType === "menu" || menuType === "link" ? (
          <FormSection title={t("menus.sectionRoute")}>
            {menuType === "menu" || iframe ? (
              <Form.Item name="path" label={t("menus.path")} className="fa-form-span">
                <Input placeholder="/path" />
              </Form.Item>
            ) : null}
            {menuType === "menu" ? (
              <>
                <Form.Item name="component_key" label={t("menus.componentKey")} className="fa-form-span">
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
                  className="fa-form-span"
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
                  className="fa-form-span"
                  rules={[{ required: true, message: t("common.required") }]}
                >
                  <Input placeholder="https://" />
                </Form.Item>
                <Form.Item
                  name="iframe"
                  label={t("menus.iframe", { defaultValue: "Iframe" })}
                  valuePropName="checked"
                >
                  <Switch
                    onChange={(checked) => {
                      if (!checked) form.setFieldValue("path", null);
                    }}
                  />
                </Form.Item>
              </>
            ) : null}
          </FormSection>
        ) : null}

        {menuType !== "button" ? (
          <FormSection title={t("menus.sectionDisplay")}>
          <Form.Item name="enabled" label={t("common.enabled")} valuePropName="checked">
            <Switch />
          </Form.Item>
          <Form.Item name="visible" label={t("menus.visible")} valuePropName="checked">
            <Switch />
          </Form.Item>
          {supportsTabControls ? (
            <>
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
            </>
          ) : null}
          {menuType === "dir" ? (
            <Form.Item
              name="always_show"
              label={t("menus.alwaysShow", { defaultValue: "Always show" })}
              valuePropName="checked"
            >
              <Switch />
            </Form.Item>
          ) : null}
          <Form.Item
            name="badge_dot"
            label={t("menus.badgeDot", { defaultValue: "Badge dot" })}
            valuePropName="checked"
          >
            <Switch />
          </Form.Item>
          <Form.Item
            name="badge_text"
            label={t("menus.badgeText", { defaultValue: "Badge text" })}
          >
            <Input maxLength={16} />
          </Form.Item>
          </FormSection>
        ) : null}

        <FormSection title={t("menus.sectionAdvanced")}>
          <Form.Item
            name="permission"
            label={t("menus.permission")}
            rules={
              menuType === "button"
                ? [{ required: true, message: t("common.required") }]
                : undefined
            }
          >
            <Input />
          </Form.Item>
          {supportsTabControls ? (
            <Form.Item
              name="active_path"
              label={t("menus.activePath", { defaultValue: "Active path" })}
            >
              <Input placeholder="/highlight" />
            </Form.Item>
          ) : null}
          <Form.Item name="sort" label={t("menus.sort")}>
            <InputNumber min={0} style={{ width: "100%" }} />
          </Form.Item>
          {menuType !== "dir" && menuType !== "button" ? (
            <Form.List name="query_params">
              {(fields, { add, remove }) => (
                <div className="fa-form-span">
                  <Typography.Text
                    strong
                    style={{ display: "block", marginBottom: 8 }}
                  >
                    {t("menus.queryParams", {
                      defaultValue: "Query parameters",
                    })}
                  </Typography.Text>
                  <Space orientation="vertical" size={8} style={{ width: "100%" }}>
                    {fields.map((field) => (
                      <Space.Compact key={field.key} block>
                        <Form.Item name={[field.name, "key"]} noStyle>
                          <Input
                            placeholder={t("menus.queryKey", {
                              defaultValue: "Key",
                            })}
                          />
                        </Form.Item>
                        <Form.Item name={[field.name, "value"]} noStyle>
                          <Input
                            placeholder={t("menus.queryValue", {
                              defaultValue: "Value",
                            })}
                          />
                        </Form.Item>
                        <Button
                          danger
                          aria-label={t("menus.removeQueryParam", {
                            defaultValue: "Remove query parameter",
                          })}
                          onClick={() => remove(field.name)}
                        >
                          ×
                        </Button>
                      </Space.Compact>
                    ))}
                    <Button
                      type="dashed"
                      block
                      onClick={() => add({ key: "", value: "" })}
                    >
                      {t("menus.addQueryParam", {
                        defaultValue: "Add query parameter",
                      })}
                    </Button>
                  </Space>
                </div>
              )}
            </Form.List>
          ) : null}
          <Form.Item
            name="description"
            label={t("menus.description", { defaultValue: "Description" })}
            className="fa-form-span"
          >
            <Input.TextArea rows={2} maxLength={200} />
          </Form.Item>
        </FormSection>
      </Form>
    </OverlayShell>
  );
}
