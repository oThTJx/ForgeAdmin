<script setup lang="ts">
import { menusResource } from "@forge/admin-core";
import CrudPage from "./CrudPage.vue";
</script>

<template>
  <CrudPage :resource="menusResource" tree />
</template>
