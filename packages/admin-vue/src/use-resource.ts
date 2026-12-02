import {
  buildListQueryString,
  newIdempotencyKey,
  type AdminMetaAction,
  type AdminMetaResource,
  type CrudFilter,
  type CrudSorter,
} from "@forge/admin-core";
import { computed, ref, watch, type Ref } from "vue";
import { useAdmin } from "./use-admin";

export type UseAdminResourceResult = {
  resource: Ref<AdminMetaResource | undefined>;
  loading: Ref<boolean>;
  error: Ref<Error | null>;
  actions: Ref<AdminMetaAction[]>;
  reload: () => Promise<void>;
  list: (opts?: {
    page?: number;
    pageSize?: number;
    filters?: CrudFilter[];
    sorters?: CrudSorter[];
    expand?: string[];
  }) => Promise<{ data: unknown[]; total: number }>;
  invokeAction: (
    actionName: string,
    input?: unknown,
    opts?: { recordId?: string; ids?: string[]; idempotencyKey?: string },
  ) => Promise<unknown>;
};

export function useAdminResource(resourceId: string): UseAdminResourceResult {
  const { client, resources } = useAdmin();
  const resource = ref<AdminMetaResource | undefined>();
  const loading = ref(true);
  const error = ref<Error | null>(null);

  async function reload() {
    loading.value = true;
    error.value = null;
    try {
      resource.value = await resources.getResource(resourceId);
    } catch (err) {
      error.value = err instanceof Error ? err : new Error(String(err));
      resource.value = undefined;
    } finally {
      loading.value = false;
    }
  }

  watch(
    () => resourceId,
    () => {
      void reload();
    },
    { immediate: true },
  );

  const actions = computed(() => resource.value?.actions ?? []);

  async function list(opts: {
    page?: number;
    pageSize?: number;
    filters?: CrudFilter[];
    sorters?: CrudSorter[];
    expand?: string[];
  } = {}) {
    const page = opts.page ?? 1;
    const pageSize = opts.pageSize ?? 10;
    const start = (page - 1) * pageSize;
    const qs = buildListQueryString({
      start,
      limit: pageSize,
      filters: opts.filters,
      sorters: opts.sorters,
      expand: opts.expand,
    });
    return client.get<{ data: unknown[]; total: number }>(
      `/admin/${resourceId}${qs}`,
    );
  }

  async function invokeAction(
    actionName: string,
    input: unknown = {},
    opts?: { recordId?: string; ids?: string[]; idempotencyKey?: string },
  ) {
    const meta = resource.value ?? (await resources.getResource(resourceId));
    const spec = meta?.actions.find((a) => a.name === actionName);
    if (!spec) {
      throw new Error(`action not found: ${resourceId}.${actionName}`);
    }
    if (!spec.accessible) {
      throw new Error(`action inaccessible: ${resourceId}.${actionName}`);
    }
    const idempotencyKey =
      opts?.idempotencyKey ??
      (spec.require_idempotency ? newIdempotencyKey() : undefined);
    const init = { idempotencyKey };
    if (spec.kind === "record") {
      if (!opts?.recordId) throw new Error("record action requires recordId");
      return client.post(
        `/admin/${resourceId}/${opts.recordId}/actions/${actionName}`,
        input,
        init,
      );
    }
    if (spec.kind === "bulk") {
      return client.post(
        `/admin/${resourceId}/actions/${actionName}`,
        { ids: opts?.ids ?? [], input },
        init,
      );
    }
    return client.post(
      `/admin/${resourceId}/actions/${actionName}`,
      input,
      init,
    );
  }

  return { resource, loading, error, actions, reload, list, invokeAction };
}
