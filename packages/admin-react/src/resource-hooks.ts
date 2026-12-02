import {
  newIdempotencyKey,
  type AdminMetaAction,
  type AdminMetaResource,
} from "@forge/admin-core";
import { useCallback, useEffect, useState } from "react";
import { useAdmin } from "./context";

export type UseAdminResourceResult = {
  resource: AdminMetaResource | undefined;
  loading: boolean;
  error: Error | null;
  reload: () => Promise<void>;
};

export function useAdminResource(resourceId: string): UseAdminResourceResult {
  const { resources } = useAdmin();
  const [resource, setResource] = useState<AdminMetaResource | undefined>();
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<Error | null>(null);

  const reload = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const next = await resources.getResource(resourceId);
      setResource(next);
    } catch (err) {
      setError(err instanceof Error ? err : new Error(String(err)));
      setResource(undefined);
    } finally {
      setLoading(false);
    }
  }, [resourceId, resources]);

  useEffect(() => {
    void reload();
  }, [reload]);

  return { resource, loading, error, reload };
}

export type UseAdminActionResult = {
  action: AdminMetaAction | undefined;
  loading: boolean;
  invoke: (
    input?: unknown,
    opts?: { recordId?: string; ids?: string[]; idempotencyKey?: string },
  ) => Promise<unknown>;
};

export function useAdminAction(
  resourceId: string,
  actionName: string,
): UseAdminActionResult {
  const { client, resources } = useAdmin();
  const [action, setAction] = useState<AdminMetaAction | undefined>();
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    void resources.getResource(resourceId).then((resource) => {
      if (cancelled) return;
      setAction(resource?.actions.find((a) => a.name === actionName));
      setLoading(false);
    });
    return () => {
      cancelled = true;
    };
  }, [resourceId, actionName, resources]);

  const invoke = useCallback(
    async (
      input: unknown = {},
      opts?: { recordId?: string; ids?: string[]; idempotencyKey?: string },
    ) => {
      const meta = await resources.getResource(resourceId);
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
        if (!opts?.recordId) {
          throw new Error("record action requires recordId");
        }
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
    },
    [actionName, client, resourceId, resources],
  );

  return { action, loading, invoke };
}
