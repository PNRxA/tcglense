<script setup lang="ts">
import { computed } from 'vue'
import { ExternalLink } from '@lucide/vue'
import type { RulesSource } from '@/lib/api'
import { formatEffectiveDate } from '@/lib/rules'

// The attribution every rules page carries (issue #761): the document's name, the date it
// took effect and its publisher, linked to the official page — the text is Wizards of the
// Coast's, not ours. `full` is the contents page's form — under an h1 that already names the
// document, so it leads with the date — plus a one-line disclaimer; the rule pages show the
// compact, self-contained line under their content.
const props = defineProps<{ source: RulesSource; effectiveDate: string; full?: boolean }>()

const effective = computed(() => formatEffectiveDate(props.effectiveDate))
const lead = computed(() => (props.full ? 'Effective' : `${props.source.name}, effective`))
</script>

<template>
  <div class="text-muted-foreground text-sm text-pretty">
    <p>
      {{ lead }}
      <time :datetime="effectiveDate" class="text-foreground font-medium">{{ effective }}</time>
      · © {{ source.publisher }} ·
      <a
        :href="source.url"
        target="_blank"
        rel="noopener noreferrer"
        class="text-primary inline-flex items-center gap-1 underline-offset-2 hover:underline"
      >
        Official rules<ExternalLink class="size-3.5" aria-hidden="true" />
        <span class="sr-only">(opens in a new tab)</span>
      </a>
    </p>
    <p v-if="full" class="mt-1">
      TCGLense is unofficial and not affiliated with {{ source.publisher }}. The official document
      is the authoritative version.
    </p>
  </div>
</template>
