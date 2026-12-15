<script setup lang="ts">
import { computed, ref } from 'vue'
import { Layers, Loader2 } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { useSaveDraftDeck } from '@/composables/useDraft'
import { ApiError, type DraftDeckResponse } from '@/lib/api'
import { deckPath } from '@/lib/universalSearch'

// Save the finished draft as a deck. With the auto-build on, the 40 the table built goes in
// `Mainboard` and the rest of the picks in `Pool` (a maybeboard); off, every pick lands in
// `Pool` and the deck is yours to build. The server's `note` and `caveats` are shown verbatim —
// they say what a saved draft is and what this save left out.
const props = defineProps<{
  game: string
  draftId: number
  productName: string
  /** The deck this draft was last saved as, if any. */
  deckId: number | null
}>()

const name = ref(`${props.productName} draft`)
const autoBuild = ref(true)
const save = useSaveDraftDeck()
const result = ref<DraftDeckResponse | null>(null)

const trimmed = computed(() => name.value.trim())
const nameProblem = computed(() =>
  trimmed.value.length > 200 ? 'A deck name is at most 200 characters.' : null,
)
const error = computed(() => {
  const failure = save.error.value
  if (!failure) return null
  return failure instanceof ApiError ? failure.message : "The deck couldn't be saved. Retry."
})

async function submit() {
  if (save.isPending.value || nameProblem.value) return
  result.value = await save
    .mutateAsync({
      game: props.game,
      id: props.draftId,
      body: { name: trimmed.value || undefined, auto_build: autoBuild.value },
    })
    .catch(() => null)
}
</script>

<template>
  <form class="bg-card space-y-3 rounded-xl border p-4" @submit.prevent="submit">
    <h2 class="text-sm font-medium">Save as a deck</h2>
    <div class="space-y-1">
      <Label for="draft-deck-name" class="text-xs">Deck name</Label>
      <Input id="draft-deck-name" v-model="name" maxlength="200" autocomplete="off" />
      <p v-if="nameProblem" class="text-destructive text-xs">{{ nameProblem }}</p>
    </div>
    <div class="flex items-start gap-3">
      <Switch
        v-model:checked="autoBuild"
        aria-labelledby="draft-auto-build-label"
        data-testid="draft-auto-build"
      />
      <div class="text-sm">
        <p id="draft-auto-build-label" class="font-medium">Build a 40-card deck for me</p>
        <p class="text-muted-foreground text-xs">
          {{
            autoBuild
              ? 'The auto-built spells and basic lands go in the main deck; the rest of your picks wait in the pool.'
              : 'Every pick goes in the pool, and you build the deck yourself.'
          }}
        </p>
      </div>
    </div>
    <Button type="submit" class="w-full" :disabled="save.isPending.value || !!nameProblem">
      <Loader2 v-if="save.isPending.value" class="size-4 animate-spin" aria-hidden="true" />
      <Layers v-else class="size-4" aria-hidden="true" />
      {{ save.isPending.value ? 'Saving…' : deckId !== null ? 'Save another copy' : 'Save deck' }}
    </Button>
    <p v-if="error" class="text-destructive text-sm" role="alert">{{ error }}</p>

    <div v-if="result" class="space-y-1 text-sm" role="status">
      <p>
        Saved as
        <RouterLink
          :to="deckPath(game, result.deck.id)"
          class="text-primary font-medium underline-offset-4 hover:underline"
          >{{ result.deck.name }}</RouterLink
        >.
      </p>
      <p class="text-muted-foreground text-xs">{{ result.note }}</p>
      <ul v-if="result.caveats.length" class="text-warning list-disc space-y-0.5 pl-4 text-xs">
        <li v-for="(caveat, index) in result.caveats" :key="index">{{ caveat }}</li>
      </ul>
    </div>
    <p v-else-if="deckId !== null" class="text-muted-foreground text-xs">
      Already saved —
      <RouterLink
        :to="deckPath(game, deckId)"
        class="text-primary underline-offset-4 hover:underline"
        >open the deck</RouterLink
      >. Saving again makes another deck.
    </p>
  </form>
</template>
