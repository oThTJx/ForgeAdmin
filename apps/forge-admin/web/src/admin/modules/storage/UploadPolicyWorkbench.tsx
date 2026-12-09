import { PlusOutlined } from "@ant-design/icons";
import { App, Button, Tag } from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { formatMiBLabel } from "./model";
import type {
  PolicySettingsResponse,
  CreateUploadPolicyBody,
  UpdateUploadPolicyBody,
  UploadPolicyView,
} from "./types";
import { UploadBoundaryForm } from "./UploadBoundaryForm";
import { UploadPolicyDrawer } from "./UploadPolicyDrawer";

type Props = {
  settings: PolicySettingsResponse;
  canManage: boolean;
  boundarySaving?: boolean;
  policySaving?: boolean;
  boundaryError?: string | null;
  onSaveBoundary: Parameters<typeof UploadBoundaryForm>[0]["onSave"];
  onBoundaryDirtyChange?: (dirty: boolean) => void;
  onCreatePolicy: (body: CreateUploadPolicyBody) => Promise<void>;
  onSavePolicy: (key: string, body: UpdateUploadPolicyBody) => Promise<void>;
  onDisablePolicy: (key: string, expectedRevision: number) => Promise<void>;
};

export function UploadPolicyWorkbench({
  settings,
  canManage,
  boundarySaving,
  policySaving,
  boundaryError,
  onSaveBoundary,
  onBoundaryDirtyChange,
  onCreatePolicy,
  onSavePolicy,
  onDisablePolicy,
}: Props) {
  const { t, i18n } = useTranslation();
  const { modal } = App.useApp();
  const [editing, setEditing] = useState<UploadPolicyView | "create" | null>(null);
  const creating = editing === "create";
  const editingView = creating ? null : editing;

  return (
    <div className="fa-storage-policy-workbench">
      <UploadBoundaryForm
        boundary={settings.boundary}
        formats={settings.formats}
        canManage={canManage}
        saving={boundarySaving}
        error={boundaryError}
        onSave={onSaveBoundary}
        onDirtyChange={onBoundaryDirtyChange}
      />

      <section className="fa-storage-policy-list" aria-label={t("storagePolicy.policiesTitle")}>
        <header className="fa-storage-section-header">
          <div>
            <h2>{t("storagePolicy.policiesTitle")}</h2>
            <p>{t("storagePolicy.policiesHint")}</p>
          </div>
          {canManage ? (
            <Button
              type="primary"
              icon={<PlusOutlined />}
              onClick={() => setEditing("create")}
            >
              {t("storagePolicy.newPolicy")}
            </Button>
          ) : null}
        </header>
        <ul className="fa-storage-policy-cards">
          {settings.policies.map((view) => {
            const title = i18n.language.startsWith("zh")
              ? view.policy.name_zh
              : view.policy.name_en;
            return (
              <li key={view.policy.key} className="fa-storage-policy-card">
                <div className="fa-storage-policy-card-main">
                  <div className="fa-storage-policy-card-title">
                    <strong>{title}</strong>
                    <Tag color={view.policy.enabled ? "processing" : "default"}>
                      {view.policy.enabled
                        ? t("storagePolicy.enabledShort")
                        : t("storagePolicy.disabledShort")}
                    </Tag>
                    {view.policy.built_in ? (
                      <Tag>{t("storagePolicy.builtIn")}</Tag>
                    ) : null}
                  </div>
                  <p>{i18n.language.startsWith("zh")
                    ? view.policy.description_zh
                    : view.policy.description_en}</p>
                  {view.validation_error ? (
                    <p className="fa-storage-policy-validation">
                      {t("storagePolicy.disabledInvalid", {
                        error: view.validation_error,
                      })}
                    </p>
                  ) : null}
                  <dl className="fa-storage-effective">
                    <div>
                      <dt>{t("storagePolicy.effectiveMaxFile")}</dt>
                      <dd>
                        {view.effective
                          ? `${formatMiBLabel(view.effective.max_file_bytes)} MiB`
                          : "-"}
                      </dd>
                    </div>
                    <div>
                      <dt>{t("storagePolicy.effectiveFormats")}</dt>
                      <dd>{view.effective?.allowed_formats.join(", ") || "-"}</dd>
                    </div>
                    <div>
                      <dt>{t("storagePolicy.revisionLabel")}</dt>
                      <dd>{view.policy.revision}</dd>
                    </div>
                  </dl>
                </div>
                {canManage ? (
                  <div className="fa-storage-policy-card-actions">
                    <Button
                      onClick={() => setEditing(view)}
                    >
                      {t("storagePolicy.editNamed", { name: title })}
                    </Button>
                    {view.policy.key !== "default" ? (
                      <Button
                        danger
                        disabled={!view.policy.enabled}
                        onClick={() => {
                          modal.confirm({
                            title: t("storagePolicy.disableTitle"),
                            content: t("storagePolicy.disableBody", { name: title }),
                            onOk: () =>
                              onDisablePolicy(view.policy.key, view.policy.revision),
                          });
                        }}
                      >
                        {t("storagePolicy.disable")}
                      </Button>
                    ) : null}
                  </div>
                ) : null}
              </li>
            );
          })}
        </ul>
      </section>

      <UploadPolicyDrawer
        open={Boolean(editing)}
        view={editingView}
        creating={creating}
        boundary={settings.boundary}
        formats={settings.formats}
        saving={policySaving}
        onClose={() => setEditing(null)}
        onCreate={async (body) => {
          await onCreatePolicy(body);
          setEditing(null);
        }}
        onSave={async (key, body) => {
          await onSavePolicy(key, body);
          setEditing(null);
        }}
      />
    </div>
  );
}
