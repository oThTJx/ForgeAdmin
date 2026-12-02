<script setup lang="ts">
import { dictItemsResource, dictTypesResource } from "@forge/admin-core";
import { tr } from "../forge-store";
import { computed, ref } from "vue";
import UiTabs from "../components/ui/UiTabs.vue";
import CrudPage from "./CrudPage.vue";

const tab = ref("types");
const items = computed(() => [
  { key: "types", label: tr("dicts.types") },
  { key: "items", label: tr("dicts.items") },
]);
</script>

<template>
  <div class="space-y-4">
    <UiTabs v-model="tab" :items="items" />
    <CrudPage v-if="tab === 'types'" :resource="dictTypesResource" />
    <CrudPage v-else :resource="dictItemsResource" />
  </div>
</template>
