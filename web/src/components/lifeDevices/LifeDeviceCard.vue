<script setup lang="ts">
import { computed, ref } from 'vue'
import { Pencil, Trash2 } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import LifeDeviceRenameDialog from '@/components/lifeDevices/LifeDeviceRenameDialog.vue'
import LifeDeviceUnpairDialog from '@/components/lifeDevices/LifeDeviceUnpairDialog.vue'
import type { LifeDevice } from '@/lib/api'
import { printerModelLine, printerPresence } from '@/lib/printers'

// One paired life counter on `/life-devices`: name, model/firmware, online / last seen, and the
// actions (rename, unpair). The presence and model wording are the printer's (same fields).
const props = defineProps<{ device: LifeDevice }>()

const presence = computed(() => printerPresence(props.device))
const modelLine = computed(() => printerModelLine(props.device))
const renameOpen = ref(false)
const unpairOpen = ref(false)
</script>

<template>
  <section class="bg-card space-y-2 rounded-xl border p-4 shadow-sm">
    <div class="flex flex-wrap items-start justify-between gap-3">
      <div class="min-w-0">
        <div class="flex flex-wrap items-center gap-2">
          <h2 class="truncate text-lg font-semibold">{{ device.name }}</h2>
          <span
            class="inline-flex items-center rounded-md px-1.5 py-0.5 text-xs font-medium"
            :class="presence.classes"
          >
            {{ presence.label }}
          </span>
        </div>
        <p class="text-muted-foreground mt-0.5 text-xs">
          <template v-if="modelLine">{{ modelLine }}</template>
          <template v-if="modelLine && presence.detail"> · </template>
          <template v-if="presence.detail">{{ presence.detail }}</template>
        </p>
      </div>
      <div class="flex flex-wrap gap-1">
        <Button variant="ghost" size="sm" type="button" @click="renameOpen = true">
          <Pencil class="size-4" /> Rename
        </Button>
        <Button
          variant="ghost"
          size="sm"
          type="button"
          class="text-muted-foreground hover:text-destructive"
          @click="unpairOpen = true"
        >
          <Trash2 class="size-4" /> Unpair
        </Button>
      </div>
    </div>

    <LifeDeviceRenameDialog v-model:open="renameOpen" :device="device" />
    <LifeDeviceUnpairDialog v-model:open="unpairOpen" :device="device" />
  </section>
</template>
