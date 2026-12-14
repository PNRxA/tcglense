<script setup lang="ts">
import { AlertTriangle } from '@lucide/vue'
import { usePlayTableContext } from '@/composables/usePlayTable'

// A refused action, said where the player is looking.
//
// A refusal ("that card is no longer in your library") is about the button just pressed, and
// that button can be anywhere: inside the zone viewer, on a phone whose log is a closed sheet,
// beside a collapsed log column. So it is not drawn inside any of them — `PlayTableBanners`
// teleports it to the body, stacked above the dialogs (`z-[60]`, as the card preview is;
// reka's dialogs sit at `z-50`), at the top of the screen, with the live random-outcome
// announcements in the same column under it, so the two never cover each other.
//
// It is **not interactive** on purpose. A modal dialog treats a press anywhere outside itself
// as "dismiss me", so a close button here would close the zone viewer under it — consuming the
// peek the player was in the middle of. It clears on the store's own timer instead
// (`PLAY_ERROR_TTL_MS`), whether or not this is mounted.
//
// The live region is the positioned container, mounted for the table's whole life and empty
// while there is no refusal: a `role="status"` node that is created already holding its text
// is often not announced at all, so the region has to exist before the text arrives. What
// comes and goes is the styled message inside it, keyed on the refusal's `seq` — so two
// identical refusals in a row are two renders, each a fresh node added to the region, rather
// than one message that seems to linger.
const table = usePlayTableContext()
</script>

<template>
  <div
    class="flex w-full justify-center"
    role="status"
    aria-live="polite"
    aria-atomic="true"
    data-play-error-region
  >
    <p
      v-if="table.store.lastError"
      :key="table.store.lastError.seq"
      class="bg-background text-destructive border-destructive/40 flex max-w-md items-start gap-2 rounded-md border px-3 py-2 text-sm shadow-lg"
      data-play-error
    >
      <AlertTriangle class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <span class="min-w-0">{{ table.store.lastError.message }}</span>
    </p>
  </div>
</template>
