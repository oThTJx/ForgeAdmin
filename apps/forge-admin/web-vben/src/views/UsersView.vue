<script setup lang="ts">
import { usersResource } from "@admin-core";
import CrudPage from "./CrudPage.vue";
</script>

<template>
  <CrudPage :resource="usersResource" />
</template>
