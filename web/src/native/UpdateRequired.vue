<script setup lang="ts">
import { computed } from 'vue'
import { Capacitor } from '@capacitor/core'
import { Download } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { storePageUrl } from './storePage'

// Shown instead of the app when the server no longer supports this version.
const props = defineProps<{ version: string; appId: string; checking: boolean }>()
defineEmits<{ recheck: [] }>()

const store = computed(() => storePageUrl(Capacitor.getPlatform(), props.appId))
</script>

<template>
  <main
    class="bg-background text-foreground p-safe flex min-h-screen flex-col items-center justify-center text-center"
  >
    <div class="max-w-md px-6 py-16">
      <Download class="text-primary mx-auto size-10" aria-hidden="true" />
      <h1 class="font-heading mt-6 text-3xl font-bold tracking-tight">Update TCGLense</h1>
      <p class="text-muted-foreground mt-4 text-balance">
        This version of the app ({{ version }}) is too old for the server. Update it to continue;
        your collection and account are safe.
      </p>
      <div class="mt-6 flex flex-col gap-2">
        <Button v-if="store" as-child size="lg">
          <a :href="store" target="_blank" rel="noopener noreferrer">Open the store</a>
        </Button>
        <p v-else class="text-sm">Open your device's app store and update TCGLense there.</p>
        <Button variant="outline" :disabled="checking" @click="$emit('recheck')">
          Check again
        </Button>
      </div>
    </div>
  </main>
</template>
