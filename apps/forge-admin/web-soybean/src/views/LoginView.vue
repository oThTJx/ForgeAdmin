<script setup lang="ts">
import { client } from "../forge-client"
import { store, tr } from "../forge-store";
import { Lock, ShieldCheck, User } from "lucide-vue-next";
import { NAlert, NButton, NCard, NForm, NFormItem, NInput } from "naive-ui";
import { onMounted, ref } from "vue";
import { useRouter } from "vue-router";

type Challenge = { id: string; image_base64: string };

const router = useRouter();
const username = ref("admin");
const password = ref("");
const entry = ref("admin");
const captchaCode = ref("");
const challenge = ref<Challenge | null>(null);
const captchaRequired = ref(false);
const advanced = ref(false);
const error = ref("");
const busy = ref(false);

async function loadCaptcha() {
  try {
    challenge.value = await client.get<Challenge>("/auth/captcha");
  } catch (err) {
    error.value = (err as Error).message;
  }
}

onMounted(async () => {
  try {
    const config = await client.get<{ captcha_required: boolean }>("/auth/login-config");
    captchaRequired.value = config.captcha_required;
    if (config.captcha_required) await loadCaptcha();
  } catch {
    /* advisory */
  }
});

async function submit() {
  error.value = "";
  busy.value = true;
  try {
    await store.login({
      username: username.value,
      password: password.value,
      entry: entry.value || "admin",
      captcha_id: challenge.value?.id,
      captcha_code: captchaCode.value || undefined,
    });
    await router.replace(store.home.value);
  } catch (err) {
    const failure = err as Error & { code?: string };
    error.value =
      captchaRequired.value && failure.code === "bad_request"
        ? tr("auth.captchaInvalid")
        : (failure.message ?? tr("auth.loginFailed"));
    if (captchaRequired.value) {
      captchaCode.value = "";
      await loadCaptcha();
    }
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <div class="relative flex min-h-screen items-center justify-center overflow-hidden bg-app-bg px-4 py-10">
    <div class="pointer-events-none absolute -left-40 -top-40 size-[520px] rounded-full bg-brand/20 blur-[130px]" />
    <div class="pointer-events-none absolute -bottom-44 -right-32 size-[480px] rounded-full bg-emerald-300/20 blur-[130px]" />
    <div class="absolute right-5 top-5 flex items-center gap-2">
      <NButton quaternary size="small" @click="store.setLocale(store.state.locale === 'zh-CN' ? 'en-US' : 'zh-CN')">
        {{ store.state.locale === "zh-CN" ? "English" : "简体中文" }}
      </NButton>
      <NButton quaternary size="small" @click="store.setThemeMode(store.isDark.value ? 'light' : 'dark')">
        {{ store.isDark.value ? tr("theme.light") : tr("theme.dark") }}
      </NButton>
    </div>
    <div class="relative grid w-full max-w-5xl gap-10 lg:grid-cols-[1.05fr_1fr]">
      <section class="hidden flex-col justify-center lg:flex">
        <div class="mb-6 flex size-12 items-center justify-center rounded-2xl bg-brand text-xl font-black text-white shadow-lg shadow-brand/30">F</div>
        <h1 class="text-4xl font-semibold tracking-tight text-app-text">Forge Admin</h1>
        <p class="mt-3 max-w-md text-app-muted">{{ tr("auth.brandTagline") }}</p>
        <ul class="mt-8 space-y-3 text-sm text-app-muted">
          <li class="flex items-center gap-2"><ShieldCheck class="size-4 text-brand" /> RBAC · field & record scope · audit</li>
          <li class="flex items-center gap-2"><ShieldCheck class="size-4 text-brand" /> HttpOnly session · captcha · lockout</li>
          <li class="flex items-center gap-2"><ShieldCheck class="size-4 text-brand" /> Naive UI shell · shared admin core</li>
        </ul>
      </section>
      <NCard class="max-w-lg shadow-xl" :bordered="false">
        <h2 class="text-2xl font-semibold tracking-tight">{{ tr("auth.signInTitle") }}</h2>
        <p class="mt-1 text-sm text-app-muted">{{ tr("auth.signInSubtitle") }}</p>
        <NAlert v-if="error" type="error" class="mt-4" :bordered="false">{{ error }}</NAlert>
        <NForm class="mt-5" label-placement="top" @submit.prevent="submit">
          <NFormItem :label="tr('auth.username')" :show-feedback="false">
            <NInput v-model:value="username" placeholder="">
              <template #prefix><User class="size-4 text-app-muted" /></template>
            </NInput>
          </NFormItem>
          <NFormItem :label="tr('auth.password')" :show-feedback="false">
            <NInput v-model:value="password" type="password" show-password-on="click">
              <template #prefix><Lock class="size-4 text-app-muted" /></template>
            </NInput>
          </NFormItem>
          <NFormItem v-if="captchaRequired" :label="tr('auth.captcha')" :show-feedback="false">
            <div class="flex w-full items-center gap-2">
              <NInput v-model:value="captchaCode" :placeholder="tr('auth.captchaPlaceholder')" />
              <button v-if="challenge" type="button" @click="loadCaptcha">
                <img :src="`data:image/png;base64,${challenge.image_base64}`" :alt="tr('auth.captcha')" class="h-8 rounded border" />
              </button>
            </div>
          </NFormItem>
          <NButton text type="primary" class="mb-2" @click="advanced = !advanced">{{ tr("auth.entry") }}</NButton>
          <NFormItem v-if="advanced" :label="tr('auth.entry')" :show-feedback="false">
            <NInput v-model:value="entry" />
          </NFormItem>
          <NButton type="primary" attr-type="submit" block size="large" :loading="busy">
            {{ tr("auth.login") }}
          </NButton>
        </NForm>
        <p class="mt-5 flex items-center justify-center gap-1.5 text-xs text-app-muted">
          <ShieldCheck class="size-3.5" /> {{ tr("auth.secure") }}
        </p>
      </NCard>
    </div>
  </div>
</template>
