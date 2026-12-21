<script setup lang="ts">
import { computed, ref } from 'vue'
import { Pencil, Trash2 } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import DeviceRenameDialog from '@/components/devices/DeviceRenameDialog.vue'
import DeviceUnpairDialog from '@/components/devices/DeviceUnpairDialog.vue'
import type { RenameDeviceMutation, UnpairDeviceMutation } from '@/composables/pairedDeviceQueries'
import { deviceModelLine, type StatusChip } from '@/lib/devices'

// One paired device on its kind's page, shared by every kind: name, status chip, model line and
// a detail (last seen), rename + unpair with their dialogs. The kind adds its own `actions`
// (before Rename) and body (default slot).
const props = defineProps<{
  device: { id: number; name: string; model: string | null; firmware: string | null }
  noun: string
  chip: StatusChip
  /** Follows the model line ("Last seen 5 min ago"). */
  detail: string | null
  rename: RenameDeviceMutation
  renameNote: string
  unpair: UnpairDeviceMutation
  unpairNote: string
}>()

const subtitle = computed(() =>
  [deviceModelLine(props.device), props.detail].filter(Boolean).join(' · '),
)
const renameOpen = ref(false)
const unpairOpen = ref(false)
</script>

<template>
  <section class="bg-card space-y-4 rounded-xl border p-4 shadow-sm">
    <div class="flex flex-wrap items-start justify-between gap-3">
      <div class="min-w-0">
        <div class="flex flex-wrap items-center gap-2">
          <h2 class="truncate text-lg font-semibold">{{ device.name }}</h2>
          <span
            class="inline-flex items-center rounded-md px-1.5 py-0.5 text-xs font-medium"
            :class="chip.classes"
          >
            {{ chip.label }}
          </span>
        </div>
        <p class="text-muted-foreground mt-0.5 text-xs">{{ subtitle }}</p>
      </div>
      <div class="flex flex-wrap gap-1">
        <slot name="actions" />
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

    <slot />

    <DeviceRenameDialog
      v-model:open="renameOpen"
      :device="device"
      :noun="noun"
      :note="renameNote"
      :rename="rename"
    />
    <DeviceUnpairDialog
      v-model:open="unpairOpen"
      :device="device"
      :noun="noun"
      :note="unpairNote"
      :unpair="unpair"
    />
  </section>
</template>
