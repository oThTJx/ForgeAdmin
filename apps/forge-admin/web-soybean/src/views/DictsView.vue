<script setup lang="ts">
import { dictItemsResource, dictTypesResource } from "@admin-core";
import { tr } from "@admin-vue";
import { NButton, NSpace } from "naive-ui";
import { ref } from "vue";
import CrudPage from "./CrudPage.vue";

const tab = ref("types");
</script>

<template>
  <div class="space-y-4">
    <NSpace>
      <NButton :type="tab === 'types' ? 'primary' : 'default'" size="small" @click="tab = 'types'">{{ tr("dicts.types") }}</NButton>
      <NButton :type="tab === 'items' ? 'primary' : 'default'" size="small" @click="tab = 'items'">{{ tr("dicts.items") }}</NButton>
    </NSpace>
    <CrudPage v-if="tab === 'types'" :resource="dictTypesResource" />
    <CrudPage v-else :resource="dictItemsResource" />
  </div>
</template>
