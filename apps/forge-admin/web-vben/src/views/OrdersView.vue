<script setup lang="ts">
import { ordersResource } from "@admin-core";
import CrudPage from "./CrudPage.vue";
</script>

<template>
  <CrudPage :resource="ordersResource" />
</template>
