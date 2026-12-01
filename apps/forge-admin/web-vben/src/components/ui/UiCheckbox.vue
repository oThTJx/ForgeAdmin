<script setup lang="ts">
const model = defineModel<boolean>({ default: false });
</script>

<template>
  <input v-model="model" type="checkbox" class="size-4 rounded border-input accent-primary" />
</template>
