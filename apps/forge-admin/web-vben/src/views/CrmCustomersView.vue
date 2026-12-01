<script setup lang="ts">
import { crmCustomersResource } from "@admin-core";
import CrudPage from "./CrudPage.vue";
</script>

<template>
  <CrudPage :resource="crmCustomersResource" />
</template>
