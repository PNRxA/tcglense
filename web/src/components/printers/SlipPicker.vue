<script setup lang="ts">
import { computed, ref, type Component } from 'vue'
import { Castle, Crown, Eye, Landmark, Sparkles, SunMoon, Ticket } from '@lucide/vue'
import { Skeleton } from '@/components/ui/skeleton'
import PrintSlipDialog from '@/components/printers/PrintSlipDialog.vue'
import { useSlipCatalogQuery } from '@/composables/printerQueries'
import type { HelperSlipInfo } from '@/lib/api'
import { DEFAULT_SLIP_LIMITS, type SlipChoice } from '@/lib/printerSlips'

// `/printers`' "Tabletop slips": one tile per built-in helper from the server's catalog (The
// Monarch, The Initiative, …) plus "Custom token", each opening `PrintSlipDialog`. Rendered
// only with a paired printer (the view decides). A failed catalog load is one muted line; the
// rest of the page is unaffected.
const catalog = useSlipCatalogQuery()
const helpers = computed(() => catalog.data.value?.helpers ?? [])
const limits = computed(() => catalog.data.value?.custom ?? DEFAULT_SLIP_LIMITS)

/** An icon per known helper id (a helper added server-side later gets the generic one). */
const HELPER_ICONS: Record<string, Component> = {
  monarch: Crown,
  initiative: Castle,
  day_night: SunMoon,
  citys_blessing: Landmark,
  ring: Eye,
}

const choice = ref<SlipChoice | null>(null)
const open = ref(false)

function openHelper(helper: HelperSlipInfo) {
  choice.value = { kind: 'helper', helper }
  open.value = true
}

function openCustom() {
  choice.value = { kind: 'custom' }
  open.value = true
}

const TILE =
  'bg-card hover:bg-accent/60 focus-visible:ring-ring/50 flex w-full items-start gap-3 ' +
  'rounded-lg border p-3 text-left transition outline-none focus-visible:ring-[3px]'
</script>

<template>
  <section class="space-y-3" aria-labelledby="slips-heading">
    <div>
      <h2 id="slips-heading" class="text-lg font-semibold">Tabletop slips</h2>
      <p class="text-muted-foreground text-sm">
        Print a helper for the table, or a token of your own — no card page needed.
      </p>
    </div>

    <div v-if="catalog.isPending.value" class="grid gap-2 sm:grid-cols-2 xl:grid-cols-3">
      <Skeleton v-for="n in 6" :key="n" class="h-[4.5rem] w-full rounded-lg" />
    </div>

    <p v-else-if="catalog.isError.value" class="text-muted-foreground text-sm" role="alert">
      Couldn't load the tabletop slips. Reload the page to try again.
    </p>

    <ul v-else class="grid gap-2 sm:grid-cols-2 xl:grid-cols-3">
      <li v-for="helper in helpers" :key="helper.id">
        <button type="button" :class="TILE" @click="openHelper(helper)">
          <component
            :is="HELPER_ICONS[helper.id] ?? Ticket"
            class="text-muted-foreground mt-0.5 size-5 shrink-0"
            aria-hidden="true"
          />
          <span class="min-w-0">
            <span class="block text-sm font-medium">{{ helper.name }}</span>
            <span class="text-muted-foreground line-clamp-2 block text-xs">
              {{ helper.summary }}
            </span>
          </span>
        </button>
      </li>
      <li>
        <button type="button" :class="[TILE, 'border-dashed']" @click="openCustom">
          <Sparkles class="text-muted-foreground mt-0.5 size-5 shrink-0" aria-hidden="true" />
          <span class="min-w-0">
            <span class="block text-sm font-medium">Custom token…</span>
            <span class="text-muted-foreground line-clamp-2 block text-xs">
              A P/T token like a 3/3 Beast, or a copy of a card — with art if you like.
            </span>
          </span>
        </button>
      </li>
    </ul>

    <PrintSlipDialog v-model:open="open" :choice="choice" :limits="limits" />
  </section>
</template>
