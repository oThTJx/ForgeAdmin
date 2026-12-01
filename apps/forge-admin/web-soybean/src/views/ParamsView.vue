<script setup lang="ts">
import { paramsResource } from "@admin-core";
import CrudPage from "./CrudPage.vue";
</script>

<template>
  <CrudPage :resource="paramsResource" />
</template>
