<script setup lang="ts">
import { deptsResource } from "@admin-core";
import CrudPage from "./CrudPage.vue";
</script>

<template>
  <CrudPage :resource="deptsResource" tree />
</template>
