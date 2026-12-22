<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { storeToRefs } from 'pinia'
import { onBeforeRouteLeave } from 'vue-router'
import { TriangleAlert } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import QuickAddBox from '@/components/collection/QuickAddBox.vue'
import ScanCandidateStrip from '@/components/collection/ScanCandidateStrip.vue'
import ScanCameraSurface from '@/components/collection/ScanCameraSurface.vue'
import ScanCaptureDock from '@/components/collection/ScanCaptureDock.vue'
import ScanCommitNotice from '@/components/collection/ScanCommitNotice.vue'
import ScanDestinationPicker from '@/components/collection/ScanDestinationPicker.vue'
import ScanMatchPanel from '@/components/collection/ScanMatchPanel.vue'
import ScanModeSwitches from '@/components/collection/ScanModeSwitches.vue'
import ScanSessionList from '@/components/collection/ScanSessionList.vue'
import { useCardScanner } from '@/composables/useCardScanner'
import { onPageHidden } from '@/composables/usePageHidden'
import { useScanSession } from '@/composables/useScanSession'
import { SCAN_PROBLEM_COPY } from '@/composables/scan/scanProblem'
import { useAutoCapture, type CaptureResult } from '@/composables/scan/useAutoCapture'
import { useScanDestinationChoice } from '@/composables/scan/useScanDestinationChoice'
import { useScanReviewScroll } from '@/composables/scan/useScanReviewScroll'
import { useScanStatusCopy } from '@/composables/scan/useScanStatusCopy'
import { usePageMeta } from '@/lib/seo'
import { useScanPreferencesStore } from '@/stores/scanPreferences'

// Scan physical cards with the phone/webcam camera into a destination — the collection by
// default, or the wish list, a binder or a deck (the picker; `?to=` deep links). A capture
// identifies the card visually and uses OCR to pin its printing. The current match remains
// tentative until it is confirmed, scanning advances to another card, or the session ends.
// Hands-free, each new card held still is captured without a tap.
usePageMeta({ title: 'Scan cards', canonicalPath: '/scan', noindex: true })

const { autoScrollToReview, handsFree } = storeToRefs(useScanPreferencesStore())
const game = ref('mtg')
const video = ref<HTMLVideoElement | null>(null)
const videoAspect = ref(3 / 4)
const {
  status,
  errorMessage,
  ocrLoading,
  cvStatus,
  interrupted,
  detectedQuad,
  autoReady,
  torchSupported,
  torchOn,
  toggleTorch,
  start,
  stop,
  switchCamera,
  capture,
} = useCardScanner(video)

const choice = useScanDestinationChoice(game)
const { binders, decks } = choice
// A deep link or remembered binder/deck that no longer exists (or is deleted mid-session) falls
// back to the collection — the session retries it until it lands, without committing to the
// gone place.
const session = useScanSession(game, choice.key, {
  destinationInvalid: choice.invalid,
  handsFree,
})
const {
  match,
  prints,
  printsFilter,
  printsFiltered,
  printsLoading,
  printsLoadingMore,
  printsError,
  printsTotal,
  printsHasMore,
  selectedId,
  selectedCard,
  owned,
  target,
  ready,
  advanceReady,
  resolving,
  finalizing,
  undoing,
  ownedError,
  candidates,
  log,
  addedCount,
  scanProblem,
  copyOffer,
  uncertain,
  pendingCopies,
  commitProblem,
  undoProblems,
  destinationNotice,
  destination,
  destinationInfo,
  destinationBinder,
  destinationDeck,
  deckSection,
  addToCollection,
  countMode,
} = session
const { handleCapture, finalizeCurrent, confirmCurrent, discardCurrent } = session

const reading = ref(false)
const stopping = ref(false)
const captureRejected = ref(false)
const isReady = computed(() => status.value === 'ready')
const cardDetected = computed(() => detectedQuad.value !== null)
const locked = computed(() => finalizing.value || resolving.value || undoing.value)
const processing = computed(() => reading.value || locked.value || stopping.value)
const captureEnabled = computed(
  () => isReady.value && cardDetected.value && advanceReady.value && !processing.value,
)
// Where the add-by-name box writes: the twin surfaces through its own dialog (logged as a
// manual add), a binder or deck by starting a tentative match in the review panel.
const holdingsList = computed(() => {
  const kind = destinationInfo.value.key.kind
  return kind === 'collection' || kind === 'wishlist' ? kind : null
})

watch([status, cardDetected], ([nextStatus, hasCard]) => {
  if (captureRejected.value && (nextStatus !== 'ready' || hasCard)) {
    captureRejected.value = false
  }
})

const { successMessage, activityLabel, statusHint, captureLabel, confirmLabel, breadcrumbs } =
  useScanStatusCopy({
    game,
    log,
    addedCount,
    match,
    destination: destinationInfo,
    advanceReady,
    cardDetected,
    processing,
    finalizing,
    stopping,
    undoing,
    resolving,
    captureRejected,
    commitProblem,
    ownedError,
    scanProblem,
    selectedCard,
    pendingCopies,
    copyOffered: computed(() => copyOffer.value !== null),
    handsFree,
    uncertain,
  })

const cameraSection = ref<HTMLElement | null>(null)
const reviewSection = ref<HTMLElement | null>(null)
const scroll = useScanReviewScroll(cameraSection, reviewSection, {
  autoScroll: autoScrollToReview,
  handsFree,
})

async function captureNow(auto = false): Promise<CaptureResult> {
  if (!captureEnabled.value) return null
  reading.value = true
  captureRejected.value = false
  try {
    const captured = await capture()
    if (!captured) {
      captureRejected.value = true
      return null
    }
    let outcome = await handleCapture(captured, { auto, canRetake: auto })
    if (outcome === 'unsure') {
      // One more look at the same card may settle it; if it moved on, the first read stands.
      const again = await capture()
      outcome = await handleCapture(again && !again.fresh ? again : captured, { auto })
    }
    // A short buzz says "got it" to someone watching the cards, not the screen; a double one
    // says "look".
    if (outcome === 'unsure' || (outcome === 'matched' && uncertain.value)) {
      navigator.vibrate?.([60, 80, 60])
    } else if (outcome === 'matched' || outcome === 'copy') navigator.vibrate?.(40)
    // Only a new card swaps in a panel to review; any other outcome leaves it unchanged.
    if (outcome === 'matched') scroll.afterScan()
    return outcome
  } finally {
    reading.value = false
  }
}

const autoCapture = useAutoCapture({
  enabled: handsFree,
  ready: autoReady,
  captureEnabled,
  blocked: computed(
    () =>
      commitProblem.value !== null ||
      ownedError.value ||
      uncertain.value ||
      scanProblem.value === 'unavailable' ||
      scanProblem.value === 'uncertain',
  ),
  hasMatch: computed(() => match.value !== null),
  cardDetected,
  capture: () => captureNow(true),
})

function scanByHand() {
  autoCapture.forget()
  void captureNow()
}

async function stopScanning() {
  // Stopping follows the same loss-prevention contract as navigation: wait for any printing
  // resolution and save the final tentative card before releasing the camera.
  if (stopping.value || finalizing.value || reading.value || resolving.value) return
  stopping.value = true
  try {
    if (!(await finalizeCurrent())) return
    discardCurrent()
    stop()
  } finally {
    stopping.value = false
  }
}

onBeforeUnmount(() => void finalizeCurrent())

// Leaving the page ends the scan: `useCardScanner` releases the camera itself, and the
// tentative card is saved here — same loss-prevention contract Stop and navigation follow.
// A backgrounded mobile tab can be discarded by the OS without ever unmounting, so this is
// the last moment the card on screen can be written at all. Clear only the card this
// finalize actually saved: a capture in flight can swap a brand-new match in while the save
// settles, and discarding "whatever is on screen now" would wipe a card never written.
onPageHidden(() => {
  const pending = match.value
  void finalizeCurrent().then((saved) => {
    if (saved && match.value === pending) discardCurrent()
  })
})

/** Wait for a capture in flight: its card is saved by the same leave, and hands-free captures
 * start on their own, so refusing the navigation would look like a dead link. */
function captureSettled(): Promise<void> {
  const busy = () => reading.value || resolving.value
  if (!busy()) return Promise.resolve()
  return new Promise((resolve) => {
    const unwatch = watch([reading, resolving], () => {
      if (busy()) return
      unwatch()
      resolve()
    })
  })
}

onBeforeRouteLeave(async () => {
  await captureSettled()
  if (!(await finalizeCurrent())) return false
  discardCurrent()
  return true
})

// Finishing with a match returns to the camera only once the panel actually cleared (a failed
// save keeps the match to retry).
async function confirmAndReturn() {
  await confirmCurrent()
  if (!match.value) scroll.backToCamera()
}

function discardAndReturn() {
  discardCurrent()
  if (!match.value) scroll.backToCamera()
}

// The pick-only box clears its term only on a yes — a busy session refuses the pick.
async function pickByName(name: string): Promise<boolean> {
  const accepted = await session.startNamedMatch(name)
  if (accepted) scroll.afterPick()
  return accepted
}
</script>

<template>
  <div
    class="mx-auto max-w-6xl px-4 pt-4 sm:pt-6 lg:pt-8"
    :class="isReady ? 'pb-32 lg:pb-8' : 'pb-4 sm:pb-6 lg:pb-8'"
  >
    <div class="hidden lg:block">
      <PageBreadcrumbs :items="breadcrumbs" />
    </div>

    <header class="scan-page-header mb-3 lg:mb-6">
      <div class="flex items-center gap-2">
        <h1 class="text-2xl font-semibold tracking-tight sm:text-3xl">Scan cards</h1>
        <span
          v-if="addedCount > 0"
          class="bg-muted text-muted-foreground rounded-full px-2 py-0.5 text-xs tabular-nums lg:hidden"
        >
          {{ addedCount }} added
        </span>
      </div>
      <p
        class="text-muted-foreground mt-1 max-w-2xl text-sm sm:text-base"
        :class="{ 'hidden lg:block': status !== 'idle' }"
      >
        {{
          handsFree
            ? 'Hold one card at a time inside the guide; it scans by itself.'
            : 'Fit one card inside the guide and tap Scan. Review the match;'
        }}
        {{ handsFree ? 'Scanning' : 'scanning' }} the next card adds the previous one to
        {{ destinationInfo.phrase }}.
      </p>
    </header>

    <!-- Where this session writes: usable before and during scanning; a change commits the
         tentative card to the old destination first (the session refuses it if that fails). -->
    <ScanDestinationPicker
      v-model:deck-section="deckSection"
      v-model:add-to-collection="addToCollection"
      class="mb-3 lg:mb-6"
      :destination="destination"
      :binders="binders"
      :decks="decks"
      :binder="destinationBinder"
      :deck="destinationDeck"
      :disabled="processing"
      @change="session.switchDestination"
    />

    <ScanModeSwitches class="mb-3 lg:mb-6" />

    <p class="sr-only" aria-live="polite">
      {{ isReady || successMessage ? statusHint : '' }}
    </p>

    <div class="grid gap-0 lg:grid-cols-2 lg:grid-rows-[auto_1fr] lg:gap-x-6">
      <section ref="cameraSection" class="min-w-0 lg:col-start-1 lg:row-start-1">
        <ScanCameraSurface
          v-model:video="video"
          v-model:aspect="videoAspect"
          :status="status"
          :error-message="errorMessage"
          :ocr-loading="ocrLoading"
          :cv-status="cvStatus"
          :interrupted="interrupted"
          :detected-quad="detectedQuad"
          :capture-enabled="captureEnabled"
          :capture-label="captureLabel"
          :processing="processing"
          :activity-label="activityLabel"
          :status-hint="statusHint"
          :torch-supported="torchSupported"
          :torch-on="torchOn"
          @toggle-torch="toggleTorch"
          @start="start"
          @capture="scanByHand"
        />
      </section>

      <ScanCaptureDock
        v-if="isReady"
        class="lg:col-start-1 lg:row-start-2"
        :status-hint="statusHint"
        :capture-label="captureLabel"
        :capture-disabled="!captureEnabled"
        :controls-disabled="processing"
        :stop-disabled="finalizing || reading || resolving || stopping"
        :stopping="stopping"
        :match-name="match?.name ?? null"
        :added-count="addedCount"
        :copy-offer="copyOffer"
        @add-copy="session.addAnotherCopy"
        @capture="scanByHand"
        @switch-camera="switchCamera"
        @stop="stopScanning"
        @review="scroll.review"
      />

      <section
        ref="reviewSection"
        class="min-w-0 space-y-4 pt-5 focus:outline-none lg:col-start-2 lg:row-span-2 lg:row-start-1 lg:space-y-6 lg:pt-0"
        tabindex="-1"
        aria-label="Scan results"
      >
        <ScanCommitNotice
          :problem="commitProblem"
          :undo-problems="undoProblems"
          :destination-notice="destinationNotice"
          :disabled="locked"
          @approve="session.approveCollectionAdd"
          @decline="session.declineCollectionAdd"
        />

        <div
          v-if="ownedError"
          class="border-destructive/40 text-destructive flex flex-wrap items-center gap-2 rounded-lg border px-3 py-2 text-sm"
        >
          <TriangleAlert class="size-4 shrink-0" aria-hidden="true" />
          <span>Couldn't read your current count for this printing.</span>
          <Button variant="outline" class="ml-auto min-h-11 lg:min-h-9" @click="session.retryOwned">
            Retry
          </Button>
        </div>

        <div
          v-if="scanProblem"
          class="border-warning/40 bg-warning/5 flex items-start gap-2 rounded-lg border px-3 py-2 text-sm"
        >
          <TriangleAlert class="mt-0.5 size-4 shrink-0 text-warning" aria-hidden="true" />
          <span>{{ SCAN_PROBLEM_COPY[scanProblem].notice }}</span>
        </div>

        <!-- Put the result before fallback tools so the card just scanned is the next thing read. -->
        <div v-if="match" class="rounded-xl border p-3 sm:p-4">
          <ScanMatchPanel
            v-model:filter="printsFilter"
            :game="game"
            :match="match"
            :prints="prints"
            :prints-filtered="printsFiltered"
            :prints-loading="printsLoading"
            :prints-loading-more="printsLoadingMore"
            :prints-error="printsError"
            :prints-total="printsTotal"
            :prints-has-more="printsHasMore"
            :selected-card="selectedCard"
            :selected-id="selectedId"
            :owned="owned"
            :target="target"
            :ready="ready"
            :uncertain="uncertain"
            :resolving="resolving"
            :owned-error="ownedError"
            :candidates="candidates"
            :disabled="locked"
            :count-mode="countMode"
            :baseline-word="destination.kind === 'wishlist' ? 'wanted' : 'had'"
            :confirm-label="confirmLabel"
            @name="session.setName"
            @select="session.selectId"
            @adjust="session.adjust"
            @confirm="confirmAndReturn"
            @discard="discardAndReturn"
            @load-more="session.loadMorePrintings"
            @retry-printings="session.retryPrintings"
          />
        </div>

        <ScanCandidateStrip
          v-if="match && candidates.length > 1"
          :game="game"
          :candidates="candidates"
          :selected-id="selectedId"
          :disabled="locked"
          @pick="session.pickCandidate"
        />

        <div
          v-else-if="isReady && !match"
          class="text-muted-foreground rounded-xl border border-dashed p-5 text-center text-sm"
        >
          The card you scan will appear here to review before it goes to
          {{ destinationInfo.phrase }}.
        </div>

        <div v-if="addedCount > 0">
          <h2 class="mb-1 text-sm font-medium">
            Added this session
            <span class="text-muted-foreground tabular-nums">({{ addedCount }})</span>
          </h2>
          <ScanSessionList :game="game" :entries="log" :disabled="locked" @undo="session.undo" />
        </div>

        <!-- The manual fallback stays on screen rather than behind a disclosure: the moment it
             is needed is the moment a card just failed to scan. It follows the destination: the
             collection/wish list through its own dialog (filed in the session history with the
             same undo), a binder/deck by starting a tentative match in the review panel above —
             never a silent write to the collection while another destination is chosen. The
             box is keyed on the list, so a destination change unmounts it: its saves report
             through a callback (with the list written to), which a pending save still reaches
             after the unmount, and are logged against that list. -->
        <div class="rounded-xl border p-3">
          <h2 class="mb-2 text-sm font-medium">Can't scan this card? Add it by name</h2>
          <QuickAddBox
            v-if="holdingsList"
            :key="holdingsList"
            :game="game"
            :list="holdingsList"
            :report-saved="session.logManualEntry"
          />
          <QuickAddBox
            v-else
            key="pick"
            :game="game"
            pick-only
            :target-label="destinationInfo.phrase"
            :accept-pick="pickByName"
          />
        </div>
      </section>
    </div>
  </div>
</template>

<style scoped>
@media (orientation: landscape) and (max-height: 31.25rem) {
  .scan-page-header {
    margin-bottom: 0.5rem;
  }

  .scan-page-header p {
    display: none;
  }
}

@media (orientation: landscape) and (max-width: 39.999rem) and (max-height: 31.25rem) {
  .scan-page-header {
    position: absolute;
    width: 1px;
    height: 1px;
    padding: 0;
    margin: -1px;
    overflow: hidden;
    clip: rect(0, 0, 0, 0);
    white-space: nowrap;
    border: 0;
  }
}
</style>
