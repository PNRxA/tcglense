<script setup lang="ts">
// The card detail's responsive frame: six slots placed into one, two or three columns. Pure
// layout — it knows nothing about cards.
//
// It answers to its **own** width (the `detail` container), never the viewport's, because the
// same body fills the full page, which loses 232px to the sidebar, and the browse-grid modal,
// which stops at 64rem:
//
//   < 36rem   one column: media · prices · ownership · core · market · more
//   ≥ 36rem   media + ownership beside prices + core, then market and more at full width
//   ≥ 62rem   media + ownership | core + more | prices + market
//
// Every slot is rendered once, in one source order; only placement changes. `prices` is the one
// cell whose visual place departs from that order (it sits under the image on a phone), so
// nothing focusable belongs in it — the tab order would jump.
//
// Cells carry their own bottom margin instead of the grid a row gap, so a cell that renders
// nothing (a card with no price) leaves no hole at the top of its column.
</script>

<template>
  <div class="@container/detail">
    <div
      class="flex flex-col gap-x-6 @min-[36rem]/detail:grid @min-[36rem]/detail:grid-cols-[minmax(0,17rem)_minmax(0,1fr)] @min-[36rem]/detail:grid-rows-[auto_1fr] @min-[36rem]/detail:items-start @min-[62rem]/detail:grid-cols-[minmax(0,17rem)_minmax(0,1fr)_minmax(0,21rem)] @min-[72rem]/detail:grid-cols-[minmax(0,19rem)_minmax(0,1fr)_minmax(0,26rem)]"
    >
      <!-- Spans the 1fr row, which soaks up whatever height this column has over its neighbour. -->
      <div
        class="contents @min-[36rem]/detail:col-start-1 @min-[36rem]/detail:row-span-2 @min-[36rem]/detail:row-start-1 @min-[36rem]/detail:block"
        data-zone="own"
      >
        <div class="order-1 mb-4 min-w-0"><slot name="media" /></div>
        <div class="order-3 mb-6 min-w-0 space-y-4 empty:hidden"><slot name="ownership" /></div>
      </div>

      <div
        class="order-4 mb-6 min-w-0 space-y-4 @min-[36rem]/detail:col-start-2 @min-[36rem]/detail:row-start-2 @min-[62rem]/detail:row-start-1"
        data-zone="core"
      >
        <slot name="core" />
      </div>

      <div
        class="contents @min-[62rem]/detail:col-start-3 @min-[62rem]/detail:row-span-2 @min-[62rem]/detail:row-start-1 @min-[62rem]/detail:block"
        data-zone="market"
      >
        <div
          class="order-2 mb-4 min-w-0 empty:hidden @min-[36rem]/detail:col-start-2 @min-[36rem]/detail:row-start-1"
        >
          <slot name="prices" />
        </div>
        <div
          class="order-5 mb-6 min-w-0 space-y-4 @min-[36rem]/detail:col-span-full @min-[36rem]/detail:row-start-3"
        >
          <slot name="market" />
        </div>
      </div>

      <div
        class="order-6 min-w-0 space-y-6 @min-[36rem]/detail:col-span-full @min-[36rem]/detail:row-start-4 @min-[62rem]/detail:col-span-1 @min-[62rem]/detail:col-start-2 @min-[62rem]/detail:row-start-2"
        data-zone="more"
      >
        <slot name="more" />
      </div>
    </div>
  </div>
</template>
