<script setup lang="ts">
import { computed, toRef } from 'vue'
import HomeAlertNotice from '@/components/home/HomeAlertNotice.vue'
import HomeCollectionPanel from '@/components/home/HomeCollectionPanel.vue'
import HomeDecksPanel from '@/components/home/HomeDecksPanel.vue'
import HomeMoversPanel from '@/components/home/HomeMoversPanel.vue'
import HomeReleasesPanel from '@/components/home/HomeReleasesPanel.vue'
import { useHomeCollection } from '@/composables/useHomeCollection'

// The signed-in Home's blocks for one game. Two columns from xl (the sidebar already takes its
// share of lg). Each block owns its read, its empty state and its failure; only "is there a
// collection at all" is shared, because the movers have nothing to say without one.
const props = defineProps<{ game: string }>()
const collection = useHomeCollection(toRef(props, 'game'))
const showMovers = computed(() => collection.showMovers.value && !collection.isEmpty.value)
</script>

<template>
  <div class="grid gap-4 xl:grid-cols-[minmax(0,1.7fr)_minmax(0,1fr)]">
    <HomeCollectionPanel :game="game" :collection="collection" />
    <div class="flex min-w-0 flex-col gap-4">
      <HomeAlertNotice />
      <HomeMoversPanel
        v-if="showMovers"
        :game="game"
        :waiting="collection.pending.value"
        class="flex-1"
      />
      <HomeReleasesPanel v-else :game="game" class="flex-1" />
    </div>
    <HomeDecksPanel :game="game" :class="showMovers ? '' : 'xl:col-span-2'" />
    <HomeReleasesPanel v-if="showMovers" :game="game" />
  </div>
</template>
