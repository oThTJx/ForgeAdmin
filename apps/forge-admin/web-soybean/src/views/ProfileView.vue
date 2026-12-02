<script setup lang="ts">
import type { Identity } from "@forge/admin-core";
import { authApi, client } from "../forge-client"
import { store, tr } from "../forge-store";
import { NAvatar, NButton, NCard, NDescriptions, NDescriptionsItem, NForm, NFormItem, NInput, NTag, useMessage } from "naive-ui";
import { computed, onMounted, ref } from "vue";
import { useRouter } from "vue-router";

const message = useMessage();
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
    message.error(tr("users.passwordRule"));
    return;
  }
  if (newPassword.value !== confirmPassword.value) {
    message.error(tr("errors.bad_request"));
    return;
  }
  saving.value = true;
  try {
    await authApi.changePassword(oldPassword.value, newPassword.value);
    message.success(tr("auth.passwordChanged"));
    await store.logout();
    await router.replace("/login");
  } catch (error) {
    message.error((error as Error).message);
  } finally {
    saving.value = false;
  }
}

const roleIds = computed(() => (Array.isArray(me.value?.role_ids) ? me.value!.role_ids : []));
const deptId = computed(() => (me.value?.dept_id ? String(me.value.dept_id) : ""));
</script>

<template>
  <div class="space-y-4">
    <h1 class="text-xl font-semibold">{{ tr("profile.title") }}</h1>
    <div class="grid gap-4 lg:grid-cols-[1fr_1.2fr]">
      <NCard :bordered="false" :title="tr('profile.account')">
        <div class="flex items-center gap-4">
          <NAvatar round :size="64" color="#18a058">{{ (me?.username ?? "U").slice(0, 1).toUpperCase() }}</NAvatar>
          <div>
            <p class="text-lg font-semibold">{{ me?.username ?? "-" }}</p>
            <div class="mt-1 flex flex-wrap gap-1.5">
              <NTag size="small" :type="me?.status === 'disabled' ? 'error' : 'success'" :bordered="false">{{ me?.status === "disabled" ? tr("users.disabled") : tr("users.active") }}</NTag>
              <NTag v-if="deptId" size="small" :bordered="false">{{ depts[deptId] ?? deptId }}</NTag>
              <NTag v-for="id in roleIds" :key="id" size="small" :bordered="false">{{ roles[id] ?? id }}</NTag>
            </div>
          </div>
        </div>
        <NDescriptions :column="1" label-placement="left" class="mt-5">
          <NDescriptionsItem label="ID">{{ me?.id ?? "-" }}</NDescriptionsItem>
          <NDescriptionsItem :label="tr('auth.username')">{{ me?.username ?? "-" }}</NDescriptionsItem>
          <NDescriptionsItem :label="tr('profile.dept')">{{ deptId ? (depts[deptId] ?? deptId) : "-" }}</NDescriptionsItem>
          <NDescriptionsItem :label="tr('profile.roles')">{{ roleIds.length ? roleIds.map((id) => roles[id] ?? id).join(", ") : "-" }}</NDescriptionsItem>
          <NDescriptionsItem :label="tr('layout.language')">{{ me?.locale ?? "-" }}</NDescriptionsItem>
        </NDescriptions>
      </NCard>
      <NCard :bordered="false" :title="tr('profile.security')">
        <p class="mb-4 text-xs text-app-muted">{{ tr("profile.changeHint") }}</p>
        <NForm label-placement="top" class="max-w-md">
          <NFormItem :label="tr('auth.oldPassword')"><NInput v-model:value="oldPassword" type="password" show-password-on="click" /></NFormItem>
          <NFormItem :label="tr('auth.newPassword')"><NInput v-model:value="newPassword" type="password" show-password-on="click" /></NFormItem>
          <NFormItem :label="tr('common.confirm')"><NInput v-model:value="confirmPassword" type="password" show-password-on="click" /></NFormItem>
          <NButton type="primary" :loading="saving" @click="changePassword">{{ tr("auth.changePassword") }}</NButton>
        </NForm>
      </NCard>
    </div>
  </div>
</template>
