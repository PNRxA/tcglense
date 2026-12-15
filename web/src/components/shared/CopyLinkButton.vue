<script setup lang="ts">
import { ref } from 'vue'
import { Check, Link } from '@lucide/vue'
import { Button } from '@/components/ui/button'

// A "Copy link" button: writes `url` to the clipboard and flips to "Copied" for two seconds.
// Clipboard access can be refused (an insecure context, a denied permission); the button then
// says so rather than claiming success.
const props = withDefaults(defineProps<{ url: string; label?: string }>(), { label: 'Copy link' })

const state = ref<'idle' | 'copied' | 'failed'>('idle')
let timer: ReturnType<typeof setTimeout> | undefined

async function copy() {
  try {
    await navigator.clipboard.writeText(props.url)
    state.value = 'copied'
  } catch {
    state.value = 'failed'
  }
  clearTimeout(timer)
  timer = setTimeout(() => {
    state.value = 'idle'
  }, 2000)
}
</script>

<template>
  <Button variant="outline" size="sm" type="button" @click="copy">
    <component :is="state === 'copied' ? Check : Link" />
    <span aria-live="polite">{{
      state === 'copied' ? 'Copied' : state === 'failed' ? "Couldn't copy" : label
    }}</span>
  </Button>
</template>
