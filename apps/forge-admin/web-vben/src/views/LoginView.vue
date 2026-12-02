<script setup lang="ts">
import { client } from "../forge-client"
import { store, tr } from "../forge-store";
import { AlertCircle, Loader2, Lock, ShieldCheck, User } from "lucide-vue-next";
import { onMounted, ref } from "vue";
import { useRouter } from "vue-router";
import UiButton from "../components/ui/UiButton.vue";
import UiCard from "../components/ui/UiCard.vue";
import UiInput from "../components/ui/UiInput.vue";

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
const locale = store.state.locale;
const dark = store.isDark;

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
  <div class="relative flex min-h-screen items-center justify-center overflow-hidden bg-background px-4 py-10">
    <div class="pointer-events-none absolute -left-40 -top-40 size-[520px] rounded-full bg-primary/25 blur-[130px]" />
    <div class="pointer-events-none absolute -bottom-44 -right-32 size-[480px] rounded-full bg-violet-500/20 blur-[130px]" />
    <div class="absolute right-5 top-5 flex items-center gap-2">
      <UiButton variant="ghost" size="sm" @click="store.setLocale(locale === 'zh-CN' ? 'en-US' : 'zh-CN')">
        {{ locale === "zh-CN" ? "English" : "简体中文" }}
      </UiButton>
      <UiButton variant="ghost" size="sm" @click="store.setThemeMode(dark ? 'light' : 'dark')">
        {{ dark ? tr("theme.light") : tr("theme.dark") }}
      </UiButton>
    </div>
    <div class="relative grid w-full max-w-5xl gap-10 lg:grid-cols-[1.05fr_1fr]">
      <section class="hidden flex-col justify-center lg:flex">
        <div class="mb-6 flex size-12 items-center justify-center rounded-2xl bg-primary text-xl font-black text-primary-foreground shadow-lg shadow-primary/30">F</div>
        <h1 class="text-4xl font-semibold tracking-tight">Forge Admin</h1>
        <p class="mt-3 max-w-md text-muted-foreground">{{ tr("auth.brandTagline") }}</p>
        <ul class="mt-8 space-y-3 text-sm text-muted-foreground">
          <li class="flex items-center gap-2"><ShieldCheck class="size-4 text-primary" /> RBAC · field & record scope · audit</li>
          <li class="flex items-center gap-2"><ShieldCheck class="size-4 text-primary" /> HttpOnly session · captcha · lockout</li>
          <li class="flex items-center gap-2"><ShieldCheck class="size-4 text-primary" /> Vue 3 shell · shared admin core</li>
        </ul>
      </section>
      <UiCard class="p-8">
        <h2 class="text-2xl font-semibold tracking-tight">{{ tr("auth.signInTitle") }}</h2>
        <p class="mt-1 text-sm text-muted-foreground">{{ tr("auth.signInSubtitle") }}</p>
        <div v-if="error" class="mt-5 flex items-start gap-2 rounded-lg border border-destructive/30 bg-destructive/10 px-3 py-2 text-sm text-destructive">
          <AlertCircle class="mt-0.5 size-4 shrink-0" />
          <span>{{ error }}</span>
        </div>
        <form class="mt-6 space-y-4" @submit.prevent="submit">
          <div class="space-y-1.5">
            <label class="text-sm font-medium">{{ tr("auth.username") }}</label>
            <div class="relative">
              <User class="absolute left-3 top-2.5 size-4 text-muted-foreground" />
              <UiInput v-model="username" class="pl-9" autocomplete="username" />
            </div>
          </div>
          <div class="space-y-1.5">
            <label class="text-sm font-medium">{{ tr("auth.password") }}</label>
            <div class="relative">
              <Lock class="absolute left-3 top-2.5 size-4 text-muted-foreground" />
              <UiInput v-model="password" type="password" class="pl-9" autocomplete="current-password" />
            </div>
          </div>
          <div v-if="captchaRequired" class="space-y-1.5">
            <label class="text-sm font-medium">{{ tr("auth.captcha") }}</label>
            <div class="flex items-center gap-2">
              <UiInput v-model="captchaCode" :placeholder="tr('auth.captchaPlaceholder')" />
              <button v-if="challenge" type="button" @click="loadCaptcha">
                <img :src="`data:image/png;base64,${challenge.image_base64}`" :alt="tr('auth.captcha')" class="h-9 rounded-md border" />
              </button>
            </div>
          </div>
          <button type="button" class="text-xs text-muted-foreground underline-offset-4 hover:underline" @click="advanced = !advanced">
            {{ tr("auth.entry") }}
          </button>
          <div v-if="advanced" class="space-y-1.5">
            <label class="text-sm font-medium">{{ tr("auth.entry") }}</label>
            <UiInput v-model="entry" />
            <p class="text-xs text-muted-foreground">{{ tr("auth.entryHint") }}</p>
          </div>
          <UiButton type="submit" size="lg" class="w-full" :disabled="busy">
            <Loader2 v-if="busy" class="size-4 animate-spin" />
            {{ tr("auth.login") }}
          </UiButton>
        </form>
        <p class="mt-5 flex items-center justify-center gap-1.5 text-xs text-muted-foreground">
          <ShieldCheck class="size-3.5" /> {{ tr("auth.secure") }}
        </p>
      </UiCard>
    </div>
  </div>
</template>
