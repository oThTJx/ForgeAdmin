<script setup lang="ts">
import { rolesResource } from "@admin-core";
import CrudPage from "./CrudPage.vue";
</script>

<template>
  <CrudPage :resource="rolesResource" />
</template>
