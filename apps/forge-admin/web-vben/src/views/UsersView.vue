<script setup lang="ts">
import { usersResource } from "@forge/admin-core";
import CrudPage from "./CrudPage.vue";
</script>

<template>
  <CrudPage :resource="usersResource" />
</template>
