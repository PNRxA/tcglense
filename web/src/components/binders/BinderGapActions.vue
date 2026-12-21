<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink } from 'vue-router'
import { Heart } from '@lucide/vue'
import { Button, buttonVariants } from '@/components/ui/button'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'
import ScanCardsLink from '@/components/collection/ScanCardsLink.vue'
import BuyListDialog, { type BuyListSource } from '@/components/wishlist/BuyListDialog.vue'
import type { ScanDestinationKey } from '@/lib/scanDestination'

// The owner's binder page, under its header: what to do about the gaps still waiting for a
// card — buy them (the shared buy-list dialog, this binder's gaps as its source), add them to
// the wish list (a confirmation first; it stays open to show the answer, with a link to the
// wish list) or scan cards straight into them. Renders nothing without reserved gaps (a public
// read has none). Presentational: the engine is `useBinderGapActions` (the page passes its
// pieces through), so a failure reaches the page's status line.
const props = defineProps<{
  game: string
  linked: boolean
  /** Reserved gaps (0 on a public read). */
  reserved: number
  /** Gaps the collection can fill now — left off the buy list and the wish-list add. */
  fillable: number
  buySource: BuyListSource
  buyNote: string | null
  buyEmpty: string
  scanGaps: ScanDestinationKey
  /** The wish-list add is in flight. */
  pending: boolean
  /** What the wish-list add did (shown in the dialog in place of the question). */
  result: string | null
}>()
/** The "Add gaps to wish list" dialog. */
const open = defineModel<boolean>('open', { default: false })
const emit = defineEmits<{ addToWishlist: [] }>()

const plural = (n: number, word: string) => `${n.toLocaleString()} ${word}${n === 1 ? '' : 's'}`
const toBuy = computed(() => Math.max(props.reserved - props.fillable, 0))
const summary = computed(() => {
  if (toBuy.value === 0) return 'Your collection can fill every gap'
  return props.fillable > 0
    ? `${plural(toBuy.value, 'gap')} your collection can’t fill`
    : `${plural(toBuy.value, 'gap')} waiting for a card`
})
</script>

<template>
  <div
    v-if="reserved > 0"
    class="mb-4 flex flex-wrap items-center gap-2"
    data-testid="binder-gap-actions"
  >
    <p class="text-muted-foreground mr-auto basis-full text-sm sm:basis-auto">
      {{ summary }}
    </p>
    <BuyListDialog
      :game="game"
      :source="buySource"
      label="Buy gaps"
      :empty-text="buyEmpty"
      cards-only
    >
      <template v-if="buyNote" #note>{{ buyNote }}</template>
    </BuyListDialog>
    <Button
      variant="outline"
      size="sm"
      :disabled="pending"
      data-testid="gaps-to-wishlist"
      @click="open = true"
    >
      <Heart class="size-4" /> Add gaps to wish list
    </Button>
    <ScanCardsLink :destination="scanGaps"> Scan to fill gaps </ScanCardsLink>
  </div>

  <Dialog v-model:open="open">
    <DialogContent class="bg-background w-[min(92vw,28rem)] rounded-xl border p-6 shadow-xl">
      <template v-if="result">
        <DialogTitle>Wish list updated</DialogTitle>
        <DialogDescription class="text-foreground mt-2 text-sm" aria-live="polite">
          {{ result }}
        </DialogDescription>
        <div class="mt-5 flex justify-end gap-2">
          <DialogClose :class="buttonVariants({ variant: 'ghost' })">Done</DialogClose>
          <RouterLink :to="`/wishlist/${game}`" :class="buttonVariants({ variant: 'default' })">
            View wish list
          </RouterLink>
        </div>
      </template>
      <template v-else>
        <DialogTitle>Add this binder’s gaps to your wish list?</DialogTitle>
        <DialogDescription class="text-muted-foreground mt-2 space-y-2 text-sm">
          <span class="block">
            Adds the cards this binder still needs to your wish list — one copy for each gap.
          </span>
          <span class="block">
            Copies already on your wish list count, so no card is added twice.
          </span>
          <span v-if="linked && fillable > 0" class="block">
            The {{ plural(fillable, 'gap') }} your collection can fill
            {{ fillable === 1 ? 'is' : 'are' }} left off.
          </span>
          <span class="block">The binder and your collection don’t change.</span>
        </DialogDescription>
        <div class="mt-5 flex justify-end gap-2">
          <DialogClose :class="buttonVariants({ variant: 'ghost' })">Cancel</DialogClose>
          <Button :disabled="pending" @click="emit('addToWishlist')"> Add to wish list </Button>
        </div>
      </template>
    </DialogContent>
  </Dialog>
</template>
