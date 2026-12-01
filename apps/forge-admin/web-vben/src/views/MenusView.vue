<script setup lang="ts">
import { menusResource } from "@admin-core";
import CrudPage from "./CrudPage.vue";
</script>

<template>
  <CrudPage :resource="menusResource" tree />
</template>
