<script setup lang="ts">
import { crmProductsResource } from "@forge/admin-core";
import CrudPage from "./CrudPage.vue";
</script>

<template>
  <CrudPage :resource="crmProductsResource" />
</template>
