<script setup lang="ts">
import { rolesResource } from "@forge/admin-core";
import CrudPage from "./CrudPage.vue";
</script>

<template>
  <CrudPage :resource="rolesResource" />
</template>
