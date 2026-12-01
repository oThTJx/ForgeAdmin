<script setup lang="ts">
const model = defineModel<boolean>({ default: false });
</script>

<template>
  <button
    type="button"
    role="switch"
    :aria-checked="model"
    class="relative inline-flex h-5 w-9 shrink-0 items-center rounded-full transition-colors"
    :class="model ? 'bg-primary' : 'bg-input'"
    @click="model = !model"
  >
    <span
      class="block size-4 rounded-full bg-white shadow transition-transform"
      :class="model ? 'translate-x-4' : 'translate-x-0.5'"
    />
  </button>
</template>
