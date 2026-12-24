<script setup lang="ts">
import { computed, type Component, type Ref } from 'vue'
import { Plus } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import { buttonVariants } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import StaleNotice from '@/components/cards/StaleNotice.vue'
import { usePublicConfigQuery } from '@/composables/usePublicConfig'

// A `/<kind>` management page, shared by every paired-device kind: the trail back to API & apps
// (whose Devices card is how you get here), the heading + "Pair a …"
// link (hidden at the per-account limit), the config / list loading and error states, the
// empty state, the device cards (default slot) and the pairing help. The kind's words come in
// through slots: `intro`, `disabled` and `help`.
const props = defineProps<{
  title: string
  icon: Component
  /** The pairing page's path. */
  pairTo: string
  noun: string
  nounPlural: string
  /** The server serves this kind. */
  enabled: boolean
  /** The list query's states. */
  query: Record<'isPending' | 'isLoadingError' | 'isRefetchError', Readonly<Ref<boolean>>>
  count: number
  /** The per-account limit. */
  max: number
}>()

const config = usePublicConfigQuery()
const atLimit = computed(() => props.count >= props.max)
</script>

<template>
  <div class="mx-auto max-w-2xl px-4 py-12">
    <PageBreadcrumbs :items="[{ label: 'API & apps', to: '/integrations' }, { label: title }]" />
    <div class="mb-8 flex flex-wrap items-end justify-between gap-4">
      <div>
        <h1 class="flex items-center gap-2 text-3xl font-semibold tracking-tight">
          <component :is="icon" class="size-7" /> {{ title }}
        </h1>
        <p class="text-muted-foreground mt-2"><slot name="intro" /></p>
      </div>
      <RouterLink
        v-if="enabled && !atLimit"
        :to="pairTo"
        :class="buttonVariants({ variant: 'outline', size: 'sm' })"
      >
        <Plus class="size-4" /> Pair a {{ noun }}
      </RouterLink>
    </div>

    <div v-if="config.isPending.value" class="grid gap-3">
      <Skeleton class="h-32 w-full rounded-xl" />
    </div>

    <slot v-else-if="!enabled" name="disabled" />

    <div v-else class="grid gap-6">
      <StaleNotice
        v-if="query.isRefetchError.value"
        :label="`Couldn't refresh — showing your last loaded ${nounPlural}.`"
      />

      <div v-if="query.isPending.value" class="grid gap-3">
        <Skeleton v-for="n in 2" :key="n" class="h-32 w-full rounded-xl" />
      </div>

      <p
        v-else-if="query.isLoadingError.value"
        class="text-destructive rounded-lg border p-4 text-sm"
      >
        Could not load your {{ nounPlural }}. Please try again.
      </p>

      <div v-else-if="count === 0" class="rounded-lg border border-dashed p-6 text-sm">
        <p class="font-medium">No {{ nounPlural }} paired yet.</p>
        <p class="text-muted-foreground mt-1 mb-4">To pair one:</p>
        <slot name="help" />
      </div>

      <template v-else>
        <slot />
        <p v-if="atLimit" class="text-muted-foreground text-sm">
          You've paired the most {{ nounPlural }} an account can have ({{ max }}). Unpair one to add
          another.
        </p>
        <details class="text-sm">
          <summary class="cursor-pointer font-medium">How to pair another {{ noun }}</summary>
          <div class="mt-3"><slot name="help" /></div>
        </details>
      </template>
    </div>
  </div>
</template>
