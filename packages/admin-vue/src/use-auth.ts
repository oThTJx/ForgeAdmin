import type { Identity, LoginVars } from "@forge/admin-core";
import { computed, ref, type Ref } from "vue";
import { useAdmin } from "./use-admin";

export type UseAdminAuthResult = {
  identity: Ref<Identity | null | undefined>;
  permissions: Ref<string[]>;
  loading: Ref<boolean>;
  authenticated: Ref<boolean>;
  login: (vars: LoginVars) => Promise<Identity>;
  logout: () => Promise<void>;
  refresh: (force?: boolean) => Promise<Identity | null>;
  can: (resource: string, action: string) => Promise<boolean>;
  canPermission: (permission: string) => Promise<boolean>;
};

export function useAdminAuth(): UseAdminAuthResult {
  const { auth, access, resources } = useAdmin();
  const identity = ref<Identity | null | undefined>(undefined);
  const loading = ref(false);

  const permissions = computed(() => identity.value?.permissions ?? []);
  const authenticated = computed(() => Boolean(identity.value));

  async function refresh(force = false): Promise<Identity | null> {
    loading.value = true;
    try {
      const me = await auth.me(force);
      identity.value = me;
      return me;
    } catch {
      identity.value = null;
      return null;
    } finally {
      loading.value = false;
    }
  }

  async function login(vars: LoginVars): Promise<Identity> {
    loading.value = true;
    try {
      await auth.login(vars);
      access.invalidate();
      resources.invalidate();
      const me = await auth.me(true);
      identity.value = me;
      return me;
    } finally {
      loading.value = false;
    }
  }

  async function logout() {
    loading.value = true;
    try {
      await auth.logout();
      access.invalidate();
      resources.invalidate();
      identity.value = null;
    } finally {
      loading.value = false;
    }
  }

  return {
    identity,
    permissions,
    loading,
    authenticated,
    login,
    logout,
    refresh,
    can: (resource, action) => access.can(resource, action),
    canPermission: (permission) => access.canPermission(permission),
  };
}
