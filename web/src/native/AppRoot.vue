<script setup lang="ts">
import { X } from '@lucide/vue'
import App from '@/App.vue'
import { Button } from '@/components/ui/button'
import { sessionNotice } from './session'
import UpdateRequired from './UpdateRequired.vue'
import { useAppShell } from './useAppShell'
import { useUpdateRequired } from './useUpdateRequired'

// The packaged app's root: the website, unless this version is too old for the server.
useAppShell()
const { updateRequired, info, recheck, checking } = useUpdateRequired()
</script>

<template>
  <UpdateRequired
    v-if="updateRequired && info"
    :version="info.version"
    :app-id="info.id"
    :checking="checking"
    @recheck="recheck()"
  />
  <template v-else>
    <App />
    <!-- Above the tab bar, or the home indicator where there is no bar. -->
    <div
      v-if="sessionNotice"
      class="bg-card text-card-foreground fixed bottom-[calc(1rem+max(var(--app-bottom-offset),var(--safe-bottom)))] inset-x-4 z-50 mx-auto flex max-w-md items-center gap-3 rounded-lg border p-3 text-sm shadow-lg"
      role="alert"
    >
      <p class="flex-1">{{ sessionNotice }}</p>
      <Button variant="ghost" size="icon" aria-label="Dismiss" @click="sessionNotice = null">
        <X />
      </Button>
    </div>
  </template>
</template>
