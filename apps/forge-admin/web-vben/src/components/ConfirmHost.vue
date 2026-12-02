<script setup lang="ts">
import { tr } from "../forge-store";
import { confirmState, resolveConfirm } from "../lib/confirm";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
</script>

<template>
  <UiDialog
    v-model:open="confirmState.open"
    :title="confirmState.title"
    :description="confirmState.description"
    hide-close
    class="max-w-md"
    @update:open="(value: boolean) => (!value ? resolveConfirm(false) : null)"
  >
    <template #footer>
      <UiButton variant="outline" @click="resolveConfirm(false)">{{ tr("common.cancel") }}</UiButton>
      <UiButton :variant="confirmState.danger ? 'destructive' : 'default'" @click="resolveConfirm(true)">
        {{ confirmState.confirmText || tr("common.confirm") }}
      </UiButton>
    </template>
  </UiDialog>
</template>
