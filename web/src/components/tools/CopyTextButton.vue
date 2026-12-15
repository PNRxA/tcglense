<script setup lang="ts">
import { onScopeDispose, ref } from 'vue'
import { Check, Copy } from '@lucide/vue'
import { Button } from '@/components/ui/button'

// A copy button for one short piece of text (a sentence to give an assistant, a code). The text
// is always on screen beside it, so a blocked clipboard needs no message — it stays selectable.
const props = defineProps<{ text: string; label?: string }>()

const copied = ref(false)
let timer: ReturnType<typeof setTimeout> | undefined
onScopeDispose(() => clearTimeout(timer))

async function copy() {
  try {
    await navigator.clipboard.writeText(props.text)
    copied.value = true
    clearTimeout(timer)
    timer = setTimeout(() => {
      copied.value = false
    }, 2000)
  } catch {
    // Clipboard blocked (insecure origin, denied permission): the text is on screen.
  }
}
</script>

<template>
  <Button type="button" variant="outline" size="sm" :aria-label="label ?? 'Copy'" @click="copy">
    <Check v-if="copied" class="text-success size-4" aria-hidden="true" />
    <Copy v-else class="size-4" aria-hidden="true" />
    <span aria-live="polite">{{ copied ? 'Copied' : 'Copy' }}</span>
  </Button>
</template>
