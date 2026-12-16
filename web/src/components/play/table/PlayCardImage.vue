<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useImageLoad } from '@/composables/useImageLoad'

// A printing that loads progressively: the hover preview's picture.
//
// The preview asks for a `large` rendition that no other surface on the table ever requests
// (every board, hand and pile draws `small`), so on a first hover those bytes are never cached.
// A bare `<img>` meant an empty frame with a floating drop shadow, then the art popping in. But
// the card being hovered is already on screen at `small`, so its thumbnail is in the browser
// cache: it paints at once, stretched and lightly blurred to hide the upscaling, and the sharp
// `large` fades in over it. A muted pulse (CardImage's skeleton) sits underneath for the rare
// case where even the thumbnail isn't there yet.
//
// **Keyed by its parent on the image identity**, so a new card (or face, or size) is a new
// instance: fresh load state and, more to the point, fresh `<img>` elements. Swapping `src` on a
// live element makes the browser keep painting the old picture until the new one decodes —
// moving the pointer from card A to card B would preview A under B's name for a moment.
//
// Only the preview opts in (`PlayCard`'s `placeholderSize`); the hundreds of table thumbnails
// stay one plain `<img>` with no load state to track.
const props = defineProps<{
  /** The rendition to show: the preview's `large`. */
  src: string
  /** The same card and face at the size the table already drew, so likely cached. */
  placeholderSrc: string
  alt: string
}>()

const {
  el: mainEl,
  loaded: mainLoaded,
  failed: mainFailed,
  onLoad: onMainLoad,
  onError: onMainError,
} = useImageLoad(() => props.src)
const {
  el: thumbEl,
  loaded: thumbLoaded,
  failed: thumbFailed,
  onLoad: onThumbLoad,
  onError: onThumbError,
} = useImageLoad(() => props.placeholderSrc)

// Registered after `useImageLoad`'s own mount hooks, so this sees their cache sync: a
// re-hovered card whose `large` is already decoded shows sharp from the first frame. Dropping
// the transition along with the opacity flip is what stops a cached image fading up from blurry
// — a transition runs off the after-change style, which then has none.
const instant = ref(false)
onMounted(() => {
  instant.value = mainLoaded.value
})

const bothFailed = computed(() => mainFailed.value && thumbFailed.value)
/** Nothing painted yet (and something still might be): pulse, like CardImage. */
const skeleton = computed(
  () => !bothFailed.value && !mainLoaded.value && (!thumbLoaded.value || thumbFailed.value),
)
</script>

<template>
  <slot v-if="bothFailed" name="fallback" />
  <div v-else class="absolute inset-0">
    <div
      v-if="skeleton"
      class="bg-muted absolute inset-0 animate-pulse motion-reduce:animate-none"
      aria-hidden="true"
      data-play-image-skeleton
    />
    <!-- Scaled a little past the frame so the blur's soft, see-through rim falls outside the
      parent's rounded clip rather than inside it — no halo of page background in either theme.
      A failed `large` leaves it as the picture, so it goes sharp and unscaled then. Once the
      `large` is up it steps out (after the fade, not across it, which would let the background
      show through mid-way) so an off-ratio printing's letterbox stays empty rather than
      rimmed with blurred art. -->
    <img
      v-if="!thumbFailed"
      ref="thumbEl"
      :src="placeholderSrc"
      alt=""
      draggable="false"
      class="absolute inset-0 h-full w-full object-contain"
      :class="[
        mainFailed ? '' : 'scale-[1.03] blur-[2px]',
        mainLoaded
          ? 'opacity-0 transition-opacity delay-200 duration-0 motion-reduce:delay-0'
          : thumbLoaded
            ? ''
            : 'opacity-0',
      ]"
      data-play-image-placeholder
      @load="onThumbLoad"
      @error="onThumbError"
    />
    <!-- Not lazy: it's on screen the instant it mounts. -->
    <img
      v-if="!mainFailed"
      ref="mainEl"
      :src="src"
      :alt="alt"
      draggable="false"
      class="absolute inset-0 h-full w-full object-contain"
      :class="[
        mainLoaded ? 'opacity-100' : 'opacity-0',
        instant ? '' : 'transition-opacity duration-200 ease-out motion-reduce:transition-none',
      ]"
      data-play-image-main
      @load="onMainLoad"
      @error="onMainError"
    />
  </div>
</template>
