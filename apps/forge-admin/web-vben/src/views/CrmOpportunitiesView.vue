<script setup lang="ts">
import { crmOpportunitiesResource } from "@forge/admin-core";
import CrudPage from "./CrudPage.vue";
</script>

<template>
  <CrudPage :resource="crmOpportunitiesResource" />
</template>
