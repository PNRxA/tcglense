<script setup lang="ts">
import PlayAnnouncements from '@/components/play/table/PlayAnnouncements.vue'
import PlayErrorBanner from '@/components/play/table/PlayErrorBanner.vue'

// The table's two transient banners, in one column so they can never cover each other: a
// refusal of the action just pressed (`PlayErrorBanner`) on top, the live server-drawn outcomes
// (`PlayAnnouncements`: a roll, a coin, an at-random pick) under it. Each is sized by its own
// text and the column stacks them in flow, so a long refusal on a phone pushes the
// announcements down rather than sliding over them.
//
// Teleported to the body and stacked above the dialogs (`z-[60]`, as the card preview is;
// reka's dialogs sit at `z-50`): a refusal is often about a button inside the zone viewer, and
// a roll's result is news whether or not a dialog is open. Non-interactive throughout
// (`pointer-events-none`), so neither can be pressed by mistake and a press "outside" a modal
// still reaches the modal's own handling. Both live regions are mounted for the table's whole
// life (a region created already holding its text is often not announced).
</script>

<template>
  <Teleport to="body">
    <div
      class="pointer-events-none top-safe-2 fixed inset-x-0 z-[60] flex flex-col items-center gap-1 px-2 sm:px-4"
      data-play-banners
    >
      <PlayErrorBanner />
      <PlayAnnouncements />
    </div>
  </Teleport>
</template>
