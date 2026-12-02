<script setup lang="ts">
import { ordersResource } from "@forge/admin-core";
import CrudPage from "./CrudPage.vue";
</script>

<template>
  <CrudPage :resource="ordersResource" />
</template>
