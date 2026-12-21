<script setup lang="ts">
import { computed } from 'vue'
import { Plus, Printer } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import { buttonVariants } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import StaleNotice from '@/components/cards/StaleNotice.vue'
import PairingHelp from '@/components/printers/PairingHelp.vue'
import PrinterCard from '@/components/printers/PrinterCard.vue'
import PrintersDisabledNotice from '@/components/printers/PrintersDisabledNotice.vue'
import SlipPicker from '@/components/printers/SlipPicker.vue'
import { usePrinters } from '@/composables/printerQueries'
import { usePublicConfigQuery } from '@/composables/usePublicConfig'
import { MAX_PRINTERS } from '@/lib/api'
import { usePageMeta } from '@/lib/seo'

// `/printers` — the signed-in user's paired thermal printers. App-only, so noindex.
usePageMeta({ title: 'Printers', canonicalPath: '/printers', noindex: true })

const config = usePublicConfigQuery()
const { query, printers, printersEnabled } = usePrinters({ poll: true })
const atLimit = computed(() => printers.value.length >= MAX_PRINTERS)
</script>

<template>
  <div class="mx-auto max-w-2xl px-4 py-12">
    <div class="mb-8 flex flex-wrap items-end justify-between gap-4">
      <div>
        <h1 class="flex items-center gap-2 text-3xl font-semibold tracking-tight">
          <Printer class="size-7" /> Printers
        </h1>
        <p class="text-muted-foreground mt-2">
          Print on a paired 58 mm thermal printer: any card from the Print button on its page, or a
          tabletop helper or token of your own from here.
        </p>
      </div>
      <RouterLink
        v-if="printersEnabled && !atLimit"
        to="/printers/pair"
        :class="buttonVariants({ variant: 'outline', size: 'sm' })"
      >
        <Plus class="size-4" /> Pair a printer
      </RouterLink>
    </div>

    <div v-if="config.isPending.value" class="grid gap-3">
      <Skeleton class="h-40 w-full rounded-xl" />
    </div>

    <PrintersDisabledNotice v-else-if="!printersEnabled" />

    <div v-else class="grid gap-6">
      <StaleNotice
        v-if="query.isRefetchError.value"
        label="Couldn't refresh — showing your last loaded printers."
      />

      <div v-if="query.isPending.value" class="grid gap-3">
        <Skeleton v-for="n in 2" :key="n" class="h-40 w-full rounded-xl" />
      </div>

      <p
        v-else-if="query.isLoadingError.value"
        class="text-destructive rounded-lg border p-4 text-sm"
      >
        Could not load your printers. Please try again.
      </p>

      <div v-else-if="printers.length === 0" class="rounded-lg border border-dashed p-6 text-sm">
        <p class="font-medium">No printers paired yet.</p>
        <p class="text-muted-foreground mt-1 mb-4">To pair one:</p>
        <PairingHelp />
      </div>

      <template v-else>
        <SlipPicker />
        <PrinterCard v-for="printer in printers" :key="printer.id" :printer="printer" />
        <p v-if="atLimit" class="text-muted-foreground text-sm">
          You've paired the most printers an account can have ({{ MAX_PRINTERS }}). Unpair one to
          add another.
        </p>
        <details class="text-sm">
          <summary class="cursor-pointer font-medium">How to pair another printer</summary>
          <div class="mt-3"><PairingHelp /></div>
        </details>
      </template>
    </div>
  </div>
</template>
