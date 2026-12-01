<script setup lang="ts">
import { crmContactsResource } from "@admin-core";
import CrudPage from "./CrudPage.vue";
</script>

<template>
  <CrudPage :resource="crmContactsResource" />
</template>
