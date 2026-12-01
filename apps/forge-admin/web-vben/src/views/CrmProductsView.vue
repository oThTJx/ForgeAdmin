<script setup lang="ts">
import { crmProductsResource } from "@admin-core";
import CrudPage from "./CrudPage.vue";
</script>

<template>
  <CrudPage :resource="crmProductsResource" />
</template>
