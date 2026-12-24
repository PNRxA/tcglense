<script setup lang="ts">
import { computed, inject } from 'vue'
import { routeLocationKey, routerKey, type LocationQueryRaw } from 'vue-router'
import { ChevronLeft, ChevronRight, Loader2 } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { isPlainLeftClick } from '@/lib/plainClick'

const page = defineModel<number>('page', { required: true })
const props = withDefaults(
  defineProps<{
    pageSize: number
    total: number
    // When true, the next page is loading: both buttons swap their chevron for a spinner and
    // disable until it resolves (issue #223). Lists that page with `keepPreviousData` pass
    // their query's `isPlaceholderData` here. Kept directionless on purpose —
    // `isPlaceholderData` can't tell a page click from an unrelated refetch (a filter change),
    // and a cache-hit navigation never toggles it, so tracking "which button was clicked"
    // would strand a stale spinner.
    loading?: boolean
    // The element marking the top of the section this pager controls. On a page change it's
    // scrolled to the top of the viewport, so the next page starts at the top of its own
    // section rather than wherever the prev/next button happened to sit (issue #258) — the
    // point being that on a page with several independently-paged sections (a sealed
    // product's card sections) each pager jumps to *its* section, not the whole page. The
    // router can't do this: a page change is a same-path `?page=` replace, indistinguishable
    // from opening the `?card=` dialog (which must NOT scroll), so its scrollBehavior
    // deliberately leaves all query-only changes alone (see router/index.ts). Optional — omit
    // to keep the current scroll position. Give the target a `scroll-mt-*` to clear any
    // sticky header sitting over it.
    scrollTarget?: HTMLElement | null
    // Whether `page` is the route's `?page=` (page 1 = the key absent — `useCardSearch`'s and
    // the product browses' URL sync). Then Prev/Next are real `<a href>` links to the current
    // URL with that page set (every other query key and the path kept, `rel="prev"`/`"next"`)
    // so crawlers can walk the listing; a plain left click still goes through the model (no
    // navigation of its own, same scroll), while a modified/middle click opens the href. A
    // pager over local state (a sealed product's per-section pages) MUST pass `false`: its
    // page isn't URL-addressable, so a link would lie. Without a router it stays buttons.
    linked?: boolean
    // The small form for a page's count row: "Page 1 of 3" then two icon buttons, named for
    // assistive tech. Same links, same behaviour.
    compact?: boolean
  }>(),
  { linked: true, compact: false },
)

const totalPages = computed(() => Math.max(1, Math.ceil(props.total / props.pageSize)))

// Optional injections (not `useRoute()`), so a pager mounted without a router — a unit test,
// an isolated story — quietly falls back to plain buttons instead of warning.
const router = inject(routerKey, null)
const route = inject(routeLocationKey, null)
const linked = computed(() => props.linked && router !== null && route !== null)

const prevDisabled = computed(() => page.value <= 1 || props.loading)
const nextDisabled = computed(() => page.value >= totalPages.value || props.loading)

/** The current URL with `?page=` set to `target` (dropped for page 1); `undefined` when the
 * pager isn't linked or that end is disabled, so a disabled end is never a followable link. */
function hrefFor(target: number, disabled: boolean): string | undefined {
  if (!linked.value || disabled || !router || !route) return undefined
  const query: LocationQueryRaw = { ...route.query }
  if (target > 1) query.page = String(target)
  else delete query.page
  return router.resolve({ path: route.path, query }).href
}

const prevHref = computed(() => hrefFor(page.value - 1, prevDisabled.value))
const nextHref = computed(() => hrefFor(page.value + 1, nextDisabled.value))

function go(target: number) {
  const next = Math.min(totalPages.value, Math.max(1, target))
  if (next === page.value) return
  page.value = next
  // Jump to the top of this pager's section. Guarded for the SSR/test DOM where a bare
  // element may lack scrollIntoView; a smooth glide unless the user asked for reduced motion.
  props.scrollTarget?.scrollIntoView?.({
    behavior: prefersReducedMotion() ? 'auto' : 'smooth',
    block: 'start',
  })
}

/** A link's click: a plain left click pages through the model exactly as the button did; a
 * modified one (new tab/window, download) is left to the browser to follow the href. */
function onLinkClick(event: MouseEvent, target: number, disabled: boolean) {
  if (!isPlainLeftClick(event)) return
  event.preventDefault()
  if (!disabled) go(target)
}

function prefersReducedMotion(): boolean {
  return window.matchMedia?.('(prefers-reduced-motion: reduce)')?.matches === true
}

// A disabled link has no `disabled` attribute to hook the button's `disabled:` styles on, so
// the same look rides `aria-disabled` instead.
const LINK_DISABLED_CLASS = 'aria-disabled:pointer-events-none aria-disabled:opacity-50'
// A full touch target on a phone.
const COMPACT_CLASS = 'max-md:size-11'
</script>

<template>
  <div
    v-if="totalPages > 1"
    class="flex items-center"
    :class="compact ? 'gap-2' : 'justify-center gap-4'"
  >
    <span v-if="compact" class="text-muted-foreground mr-1 text-sm tabular-nums">
      Page {{ page }} of {{ totalPages }}
    </span>
    <Button
      v-if="linked"
      as="a"
      variant="outline"
      :size="compact ? 'icon-sm' : 'sm'"
      :class="[LINK_DISABLED_CLASS, compact && COMPACT_CLASS]"
      :aria-label="compact ? 'Previous page' : undefined"
      :href="prevHref"
      :rel="prevHref ? 'prev' : undefined"
      :role="prevDisabled ? 'link' : undefined"
      :aria-disabled="prevDisabled ? 'true' : undefined"
      @click="onLinkClick($event, page - 1, prevDisabled)"
    >
      <Loader2 v-if="loading" class="animate-spin" />
      <ChevronLeft v-else />
      <template v-if="!compact">Prev</template>
    </Button>
    <Button
      v-else
      variant="outline"
      :size="compact ? 'icon-sm' : 'sm'"
      :class="compact && COMPACT_CLASS"
      :aria-label="compact ? 'Previous page' : undefined"
      :disabled="prevDisabled"
      @click="go(page - 1)"
    >
      <Loader2 v-if="loading" class="animate-spin" />
      <ChevronLeft v-else />
      <template v-if="!compact">Prev</template>
    </Button>
    <span v-if="!compact" class="text-muted-foreground text-sm tabular-nums">
      Page {{ page }} of {{ totalPages }}
    </span>
    <Button
      v-if="linked"
      as="a"
      variant="outline"
      :size="compact ? 'icon-sm' : 'sm'"
      :class="[LINK_DISABLED_CLASS, compact && COMPACT_CLASS]"
      :aria-label="compact ? 'Next page' : undefined"
      :href="nextHref"
      :rel="nextHref ? 'next' : undefined"
      :role="nextDisabled ? 'link' : undefined"
      :aria-disabled="nextDisabled ? 'true' : undefined"
      @click="onLinkClick($event, page + 1, nextDisabled)"
    >
      <template v-if="!compact">Next</template>
      <Loader2 v-if="loading" class="animate-spin" />
      <ChevronRight v-else />
    </Button>
    <Button
      v-else
      variant="outline"
      :size="compact ? 'icon-sm' : 'sm'"
      :class="compact && COMPACT_CLASS"
      :aria-label="compact ? 'Next page' : undefined"
      :disabled="nextDisabled"
      @click="go(page + 1)"
    >
      <template v-if="!compact">Next</template>
      <Loader2 v-if="loading" class="animate-spin" />
      <ChevronRight v-else />
    </Button>
  </div>
</template>
