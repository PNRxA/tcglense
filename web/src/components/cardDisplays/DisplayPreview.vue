<script setup lang="ts">
import { computed } from 'vue'
import { LoaderCircle, TriangleAlert } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import GrayCanvas from '@/components/devices/GrayCanvas.vue'
import { useDisplayPreviewQuery, type DisplayPreviewTarget } from '@/composables/cardDisplayQueries'
import { displayPreviewErrorMessage, isDisplayRefusal } from '@/lib/cardDisplays'
import { uprightDisplayImage } from '@/lib/cardDisplayRaster'

// What a display shows (or would show) for a card: the server's raster for that very panel,
// turned upright and drawn in a plain bezel. Both callers read the same cached query.
const props = defineProps<{ target: DisplayPreviewTarget; label: string }>()

const preview = useDisplayPreviewQuery(() => props.target)
const image = computed(() => (preview.data.value ? uprightDisplayImage(preview.data.value) : null))
const canRetry = computed(() => !isDisplayRefusal(preview.error.value))
</script>

<template>
  <div class="bg-muted rounded-lg border p-2">
    <GrayCanvas
      v-if="image"
      :image="image"
      :label="label"
      class="block h-auto w-full rounded-sm bg-white"
    />
    <div
      v-else-if="preview.error.value && !preview.isFetching.value"
      class="flex min-h-40 flex-col items-center justify-center gap-2 p-2 text-center text-xs"
      role="alert"
    >
      <TriangleAlert class="text-destructive size-4 shrink-0" />
      <p class="text-muted-foreground">{{ displayPreviewErrorMessage(preview.error.value) }}</p>
      <Button v-if="canRetry" variant="outline" size="sm" type="button" @click="preview.refetch()">
        Try again
      </Button>
    </div>
    <div v-else class="text-muted-foreground flex min-h-40 items-center justify-center">
      <LoaderCircle class="size-4 animate-spin" />
      <span class="sr-only">Preparing the preview…</span>
    </div>
  </div>
</template>
