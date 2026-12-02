<script setup lang="ts">
import { paramsResource } from "@forge/admin-core";
import CrudPage from "./CrudPage.vue";
</script>

<template>
  <CrudPage :resource="paramsResource" />
</template>
