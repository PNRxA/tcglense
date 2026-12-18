<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { paintBitmap, unpackRaster, type WireRaster } from '@/lib/printer/raster'

// The preview of a print: the server-rendered raster painted dot for dot on a "paper strip" —
// the same bytes the printer receives, so what you see is what prints. Drawn at the raster's
// native 384 px and scaled with nearest-neighbour so the 1-bit dots stay sharp.
const props = defineProps<{ raster: WireRaster; label: string }>()

const canvas = ref<HTMLCanvasElement | null>(null)
const bitmap = computed(() => unpackRaster(props.raster))

function paint() {
  if (canvas.value) paintBitmap(canvas.value, bitmap.value)
}

onMounted(paint)
watch(bitmap, paint)
</script>

<template>
  <div class="rounded-md border bg-white p-2 shadow-inner">
    <canvas
      ref="canvas"
      role="img"
      :aria-label="label"
      class="mx-auto block w-full max-w-[384px] [image-rendering:pixelated]"
    />
  </div>
</template>
