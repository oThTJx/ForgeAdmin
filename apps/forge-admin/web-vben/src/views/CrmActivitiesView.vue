<script setup lang="ts">
import { crmActivitiesResource } from "@forge/admin-core";
import CrudPage from "./CrudPage.vue";
</script>

<template>
  <CrudPage :resource="crmActivitiesResource" />
</template>
