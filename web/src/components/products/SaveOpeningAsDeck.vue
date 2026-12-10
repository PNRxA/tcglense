<script setup lang="ts">
import { computed, ref } from 'vue'
import { useRouter } from 'vue-router'
import { Layers, Loader2 } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { ApiError } from '@/lib/api'
import { useDeckFromOpeningMutation } from '@/composables/useDecks'
import { useAuthStore } from '@/stores/auth'

// "Save as deck" for a simulated sealed opening (issue #763): the server replays the seeded
// opening (`POST /api/decks/{game}/from-opening`) — the same `(product, seed, copies)` the
// opener panel shows — into a new deck's `Pool` maybeboard section, beside an empty
// `Mainboard` to build in. Offered only to a signed-in visitor, and only for an opening that
// names its seed (the opener always mints one, so what is saved is what is shown).
//
// The wording stays qualified like the rest of the panel: one simulated opening, not a real
// copy, and not cards the visitor owns — nothing is added to the collection.
const props = defineProps<{
  game: string
  productId: string
  seed: number | null
  copies: number
  // The opener is mid-deal: the cards on screen are the previous roll, so saving waits.
  disabled?: boolean
}>()

const auth = useAuthStore()
const router = useRouter()
const mutation = useDeckFromOpeningMutation()
const error = ref('')

const show = computed(() => auth.sessionResolved && auth.isAuthenticated && props.seed !== null)

// Held from the click until the navigation to the new deck has settled, not just while the
// mutation runs: the deck route is lazily imported, so between the deck being created and the
// page changing the button would otherwise come back — and a second click would make a second,
// identical pool deck (the server does not dedupe). Set synchronously, so a fast double click
// can't slip past it either.
const saving = ref(false)
const busy = computed(() => saving.value || mutation.isPending.value)

async function save() {
  if (props.seed === null || saving.value) return
  saving.value = true
  error.value = ''
  try {
    const created = await mutation.mutateAsync({
      game: props.game,
      body: { product_id: props.productId, seed: props.seed, copies: props.copies },
    })
    // The deck exists by now, so a failed navigation (a stale route chunk, which the router's
    // own `onError` recovers from) must not read as "could not be saved".
    await router.push(`/decks/${created.deck.game}/${created.deck.id}`).catch(() => undefined)
  } catch (failure) {
    error.value =
      failure instanceof ApiError ? failure.message : 'The deck could not be saved. Please retry.'
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <div v-if="show" class="flex flex-col items-start gap-1">
    <Button type="button" variant="outline" :disabled="disabled || busy" @click="save">
      <Loader2 v-if="busy" class="size-4 animate-spin" aria-hidden="true" />
      <Layers v-else class="size-4" aria-hidden="true" />
      {{ busy ? 'Saving…' : 'Save as deck' }}
    </Button>
    <p class="text-muted-foreground max-w-sm text-xs">
      Saves this simulated opening as a sealed pool to build a deck from. It is one roll, not a real
      copy, and not cards you own — nothing is added to your collection.
    </p>
    <p v-if="error" class="text-destructive max-w-sm text-xs" role="alert">{{ error }}</p>
  </div>
</template>
