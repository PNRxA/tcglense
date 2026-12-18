<script setup lang="ts">
import { onMounted, ref, watch } from 'vue'
import { paintBitmap } from '@/lib/printer/canvas'
import type { Bitmap } from '@/lib/printer/raster'

// The live preview of a print: the packed raster's own bitmap painted dot for dot on a
// "paper strip" (unpacked from exactly what is sent, so what you see is what prints). Drawn at
// the raster's native 384 px and scaled with nearest-neighbour so the 1-bit dots stay sharp.
const props = defineProps<{ bitmap: Bitmap; label: string }>()

const canvas = ref<HTMLCanvasElement | null>(null)

function paint() {
  if (canvas.value) paintBitmap(canvas.value, props.bitmap)
}

onMounted(paint)
watch(() => props.bitmap, paint)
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
