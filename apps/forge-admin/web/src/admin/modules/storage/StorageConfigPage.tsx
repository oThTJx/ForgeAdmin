import { ReloadOutlined } from "@ant-design/icons";
import { useQueryClient } from "@tanstack/react-query";
import { App, Button, Skeleton, Tabs } from "antd";
import { useCallback, useState } from "react";
import { useTranslation } from "react-i18next";
import { useIdentity } from "@/admin/auth/identity";
import { adminQueryKeys } from "@/admin/query/keys";
import { hasPermission } from "@/admin/shell/resources";
import { AdminPage } from "@/components/AdminPage";
import { AdminState } from "@/components/AdminState";
import { adminApi } from "@/forge-client";
import { useAsyncResource } from "@/shell/use-async-resource";
import { ProviderConsole } from "../integrations/ProviderConsole";
import { useProviderCatalog } from "../integrations/useProviderCatalog";
import type { PolicySettingsResponse } from "./types";
import { UploadPolicyWorkbench } from "./UploadPolicyWorkbench";

function emptySettings(): PolicySettingsResponse {
  return {
    boundary: {
      revision: 0,
      max_file_bytes: 0,
      allowed_formats: [],
      max_image_width: 0,
      max_image_height: 0,
      max_image_pixels: 0,
      quota_bytes_per_owner: 0,
      upload_intent_ttl_secs: 0,
      updated_at_unix: 0,
      updated_by: "",
    },
    policies: [],
    formats: [],
    actions: { can_manage: false },
  };
}

export function StorageConfigPage() {
  const { t } = useTranslation();
  const { message, modal } = App.useApp();
  const queryClient = useQueryClient();
  const { data: identity } = useIdentity<{ permissions?: string[] }>();
  const permissions = identity?.permissions ?? [];
  const allowWrite = hasPermission(permissions, "integrations", "update");
  const canReadPolicies =
    permissions.includes("*") ||
    hasPermission(permissions, "storage.policies", "read") ||
    permissions.includes("storage.policies.read");
  const canManagePolicies =
    permissions.includes("*") ||
    hasPermission(permissions, "storage.policies", "manage") ||
    permissions.includes("storage.policies.manage");
  const [activeTab, setActiveTab] = useState("backend");
  const [boundarySaving, setBoundarySaving] = useState(false);
  const [policySaving, setPolicySaving] = useState(false);
  const [boundaryError, setBoundaryError] = useState<string | null>(null);
  const [providerDirty, setProviderDirty] = useState(false);
  const [boundaryDirty, setBoundaryDirty] = useState(false);

  const providers = useProviderCatalog("storage");
  const policies = useAsyncResource(
    adminQueryKeys.storage.policySettings(),
    useCallback(async () => {
      const response = await adminApi.storagePolicies.settings();
      return response.data;
    }, []),
    emptySettings(),
  );

  const policyPanel = !canReadPolicies ? (
    <AdminState
      title={t("storagePolicy.noPolicyAccessTitle")}
      description={t("storagePolicy.noPolicyAccessBody")}
    />
  ) : policies.initialLoading ? (
    <Skeleton active paragraph={{ rows: 8 }} />
  ) : policies.error ? (
    <AdminState
      tone="error"
      title={t("states.loadFailedTitle")}
      description={policies.error ?? t("storagePolicy.loadFailed")}
      action={<Button onClick={() => void policies.reload()}>{t("common.retry")}</Button>}
    />
  ) : policies.data.boundary.revision < 1 ? (
    <AdminState
      tone="error"
      title={t("states.loadFailedTitle")}
      description={t("storagePolicy.loadFailed")}
      action={<Button onClick={() => void policies.reload()}>{t("common.retry")}</Button>}
    />
  ) : (
    <UploadPolicyWorkbench
      settings={policies.data}
      canManage={canManagePolicies}
      boundarySaving={boundarySaving}
      policySaving={policySaving}
      boundaryError={boundaryError}
      onSaveBoundary={async (body) => {
        setBoundarySaving(true);
        setBoundaryError(null);
        try {
          await adminApi.storagePolicies.updateBoundary(body);
          message.success(t("storagePolicy.boundarySaved"));
          await queryClient.invalidateQueries({
            queryKey: adminQueryKeys.storage.all(),
          });
        } catch (error) {
          const text = error instanceof Error ? error.message : String(error);
          setBoundaryError(text);
          throw error;
        } finally {
          setBoundarySaving(false);
        }
      }}
      onBoundaryDirtyChange={setBoundaryDirty}
      onCreatePolicy={async (body) => {
        setPolicySaving(true);
        try {
          await adminApi.storagePolicies.create(body);
          message.success(t("storagePolicy.policyCreated"));
          await queryClient.invalidateQueries({
            queryKey: adminQueryKeys.storage.all(),
          });
        } catch (error) {
          message.error(error instanceof Error ? error.message : String(error));
          throw error;
        } finally {
          setPolicySaving(false);
        }
      }}
      onSavePolicy={async (key, body) => {
        setPolicySaving(true);
        try {
          await adminApi.storagePolicies.update(key, body);
          message.success(t("storagePolicy.policySaved"));
          await queryClient.invalidateQueries({
            queryKey: adminQueryKeys.storage.all(),
          });
        } catch (error) {
          message.error(error instanceof Error ? error.message : String(error));
          throw error;
        } finally {
          setPolicySaving(false);
        }
      }}
      onDisablePolicy={async (key, expectedRevision) => {
        try {
          await adminApi.storagePolicies.disable(key, expectedRevision);
          message.success(t("storagePolicy.policyDisabled"));
          await queryClient.invalidateQueries({
            queryKey: adminQueryKeys.storage.all(),
          });
        } catch (error) {
          message.error(error instanceof Error ? error.message : String(error));
          throw error;
        }
      }}
    />
  );

  return (
    <AdminPage
      title={t("storagePolicy.pageTitle")}
      extra={
        <Button
          icon={<ReloadOutlined />}
          loading={providers.resource.loading || policies.loading}
          onClick={() => {
            void providers.resource.reload();
            void policies.reload();
          }}
        >
          {t("common.refresh")}
        </Button>
      }
    >
      <Tabs
        className="fa-storage-config-tabs"
        activeKey={activeTab}
        onChange={(nextTab) => {
          if (nextTab === activeTab) return;
          if (!providerDirty && !boundaryDirty) {
            setActiveTab(nextTab);
            return;
          }
          modal.confirm({
            title: t("storagePolicy.unsavedTitle"),
            content: t("storagePolicy.unsavedBody"),
            okText: t("storagePolicy.leaveWithoutSaving"),
            cancelText: t("common.cancel"),
            onOk: () => {
              setProviderDirty(false);
              setBoundaryDirty(false);
              setActiveTab(nextTab);
            },
          });
        }}
        items={[
          { key: "backend", label: t("storagePolicy.tabBackend") },
          { key: "policies", label: t("storagePolicy.tabPolicies") },
        ]}
      />
      {activeTab === "backend" ? (
        <ProviderConsole
          kind="storage"
          providers={providers.providers}
          resource={providers.resource}
          summary={providers.summary}
          allowWrite={allowWrite}
          onDirtyChange={setProviderDirty}
        />
      ) : (
        policyPanel
      )}
    </AdminPage>
  );
}
