<script setup lang="ts">
import { computed } from 'vue'
import GrayCanvas from '@/components/devices/GrayCanvas.vue'
import { bitmapToGray, unpackRaster, type WireRaster } from '@/lib/printer/raster'

// The preview of a print: the server-rendered raster painted dot for dot on a "paper strip" —
// the same bytes the printer receives, so what you see is what prints. Drawn at the raster's
// native 384 px and scaled with nearest-neighbour so the 1-bit dots stay sharp.
const props = defineProps<{ raster: WireRaster; label: string }>()

const image = computed(() => bitmapToGray(unpackRaster(props.raster)))
</script>

<template>
  <div class="rounded-md border bg-white p-2 shadow-inner">
    <GrayCanvas
      :image="image"
      :label="label"
      class="mx-auto block w-full max-w-[384px] [image-rendering:pixelated]"
    />
  </div>
</template>
