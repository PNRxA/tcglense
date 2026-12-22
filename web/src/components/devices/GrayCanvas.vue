<script setup lang="ts">
import { onMounted, ref, watch } from 'vue'
import { paintGrayImage, type GrayImage } from '@/lib/grayImage'

// A decoded device raster on a canvas, one canvas pixel per dot; the parent sizes it.
const props = defineProps<{ image: GrayImage; label: string }>()

const canvas = ref<HTMLCanvasElement | null>(null)

function paint() {
  if (canvas.value) paintGrayImage(canvas.value, props.image)
}

onMounted(paint)
watch(() => props.image, paint)
</script>

<template>
  <canvas ref="canvas" role="img" :aria-label="label" />
</template>
