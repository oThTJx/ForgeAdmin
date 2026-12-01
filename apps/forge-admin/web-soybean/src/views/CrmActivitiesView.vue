<script setup lang="ts">
import { crmActivitiesResource } from "@admin-core";
import CrudPage from "./CrudPage.vue";
</script>

<template>
  <CrudPage :resource="crmActivitiesResource" />
</template>
