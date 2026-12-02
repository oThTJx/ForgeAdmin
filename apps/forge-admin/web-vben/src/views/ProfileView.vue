<script setup lang="ts">
import type { Identity } from "@forge/admin-core";
import { authApi, client } from "../forge-client"
import { store, tr } from "../forge-store";
import { Loader2, Lock, ShieldCheck } from "lucide-vue-next";
import { computed, onMounted, ref } from "vue";
import { useRouter } from "vue-router";
import { toast } from "vue-sonner";
import PageHeader from "../components/PageHeader.vue";
import UiBadge from "../components/ui/UiBadge.vue";
import UiButton from "../components/ui/UiButton.vue";
import UiCard from "../components/ui/UiCard.vue";
import UiInput from "../components/ui/UiInput.vue";

const router = useRouter();
const me = ref<Identity | null>(null);
const depts = ref<Record<string, string>>({});
const roles = ref<Record<string, string>>({});
const oldPassword = ref("");
const newPassword = ref("");
const confirmPassword = ref("");
const saving = ref(false);

onMounted(async () => {
  me.value = await authApi.me(true);
  const [deptRows, roleRows] = await Promise.all([
    client.get<{ data: Array<{ id: string; name: string }> }>("/admin/depts?_limit=200").then((body) => body.data ?? []).catch(() => []),
    client.get<{ data: Array<{ id: string; name: string }> }>("/admin/roles?_limit=200").then((body) => body.data ?? []).catch(() => []),
  ]);
  depts.value = Object.fromEntries(deptRows.map((row) => [row.id, row.name]));
  roles.value = Object.fromEntries(roleRows.map((row) => [row.id, row.name]));
});

async function changePassword() {
  if (newPassword.value.length < 8) {
    toast.error(tr("users.passwordRule"));
    return;
  }
  if (newPassword.value !== confirmPassword.value) {
    toast.error(tr("errors.bad_request"));
    return;
  }
  saving.value = true;
  try {
    await authApi.changePassword(oldPassword.value, newPassword.value);
    toast.success(tr("auth.passwordChanged"));
    await store.logout();
    await router.replace("/login");
  } catch (error) {
    toast.error((error as Error).message);
  } finally {
    saving.value = false;
  }
}

const roleIds = computed(() => (Array.isArray(me.value?.role_ids) ? me.value!.role_ids : []));
const deptId = computed(() => (me.value?.dept_id ? String(me.value.dept_id) : ""));
</script>

<template>
  <div class="space-y-4">
    <PageHeader :title="tr('profile.title')" />
    <div class="grid gap-4 lg:grid-cols-[1fr_1.2fr]">
      <UiCard class="p-5">
        <h3 class="text-base font-semibold">{{ tr("profile.account") }}</h3>
        <div class="mt-4 flex items-center gap-4">
          <span class="flex size-16 items-center justify-center rounded-full bg-primary/10 text-xl font-semibold text-primary">
            {{ (me?.username ?? "U").slice(0, 1).toUpperCase() }}
          </span>
          <div>
            <p class="text-lg font-semibold">{{ me?.username ?? "-" }}</p>
            <div class="mt-1 flex flex-wrap gap-1.5">
              <UiBadge :variant="me?.status === 'disabled' ? 'destructive' : 'success'">{{ me?.status === "disabled" ? tr("users.disabled") : tr("users.active") }}</UiBadge>
              <UiBadge v-if="deptId" variant="secondary">{{ depts[deptId] ?? deptId }}</UiBadge>
              <UiBadge v-for="id in roleIds" :key="id">{{ roles[id] ?? id }}</UiBadge>
            </div>
          </div>
        </div>
        <dl class="mt-5 grid gap-3 text-sm sm:grid-cols-2">
          <div><dt class="text-xs text-muted-foreground">ID</dt><dd class="mt-0.5">{{ me?.id ?? "-" }}</dd></div>
          <div><dt class="text-xs text-muted-foreground">{{ tr("auth.username") }}</dt><dd class="mt-0.5">{{ me?.username ?? "-" }}</dd></div>
          <div><dt class="text-xs text-muted-foreground">{{ tr("profile.dept") }}</dt><dd class="mt-0.5">{{ deptId ? (depts[deptId] ?? deptId) : "-" }}</dd></div>
          <div><dt class="text-xs text-muted-foreground">{{ tr("profile.roles") }}</dt><dd class="mt-0.5">{{ roleIds.length ? roleIds.map((id) => roles[id] ?? id).join(", ") : "-" }}</dd></div>
          <div><dt class="text-xs text-muted-foreground">{{ tr("layout.language") }}</dt><dd class="mt-0.5">{{ me?.locale ?? "-" }}</dd></div>
        </dl>
      </UiCard>
      <UiCard class="p-5">
        <h3 class="flex items-center gap-2 text-base font-semibold"><ShieldCheck class="size-4" /> {{ tr("profile.security") }}</h3>
        <p class="mt-1 text-xs text-muted-foreground">{{ tr("profile.changeHint") }}</p>
        <div class="mt-4 space-y-4">
          <div class="space-y-1.5">
            <label class="text-sm font-medium">{{ tr("auth.oldPassword") }}</label>
            <div class="relative"><Lock class="absolute left-3 top-2.5 size-4 text-muted-foreground" /><UiInput v-model="oldPassword" type="password" class="pl-9" autocomplete="current-password" /></div>
          </div>
          <div class="space-y-1.5">
            <label class="text-sm font-medium">{{ tr("auth.newPassword") }}</label>
            <div class="relative"><Lock class="absolute left-3 top-2.5 size-4 text-muted-foreground" /><UiInput v-model="newPassword" type="password" class="pl-9" autocomplete="new-password" /></div>
          </div>
          <div class="space-y-1.5">
            <label class="text-sm font-medium">{{ tr("common.confirm") }}</label>
            <UiInput v-model="confirmPassword" type="password" autocomplete="new-password" />
          </div>
          <UiButton :disabled="saving" @click="changePassword">
            <Loader2 v-if="saving" class="size-4 animate-spin" />
            {{ tr("auth.changePassword") }}
          </UiButton>
        </div>
      </UiCard>
    </div>
  </div>
</template>
