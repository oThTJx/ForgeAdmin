<script setup lang="ts">
import { deptsResource } from "@forge/admin-core";
import CrudPage from "./CrudPage.vue";
</script>

<template>
  <CrudPage :resource="deptsResource" tree />
</template>
