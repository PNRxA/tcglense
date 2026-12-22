import { onBeforeUnmount, readonly, ref, watch, type Ref } from 'vue'
import { onPageHidden } from '@/composables/usePageHidden'
import { createCardLock } from '@/lib/scan/cardLock'
import { createCardPresence } from '@/lib/scan/cardPresence'
import { detectCardQuad, quadArea, toGray, warpToRect, type Quad } from '@/lib/scan/detect'
import { detectFoilStarInStrip, STAR_REGION } from '@/lib/scan/foilStar'
import { createFrameGrabber } from '@/lib/scan/frameGrabber'
import { cropImageData, priorSearchWindow } from '@/lib/scan/guidedDetect'
import { detectCardQuadCv, loadOpenCv } from '@/lib/scan/opencvDetect'
import { hamming, phashFromRgba } from '@/lib/scan/phash'
import { guideTarget } from '@/lib/scan/quadSelect'
import { cornerMetrics } from '@/lib/scan/quadTracker'
import { SET_REGION } from '@/lib/scan/regions'
import { enhanceForOcr, readEitherWay, SET_LINE_CARD_WIDTH } from '@/lib/scan/setLine'
import { createSetLineReader } from '@/lib/scan/setLineReader'
import { flipQuad, warpCardRegion, type Pixels, type PixelSource } from '@/lib/scan/stripWarp'
import { createTrackControls } from '@/lib/scan/trackControls'
import { hashFrame } from '@/lib/scan/variantHasher'

// Camera + on-device vision engine for the card scanner. Owns the getUserMedia stream
// and turns "the current video frame" into what the session needs to identify the card:
// a perceptual-hash **fingerprint** of the deskewed card (which drives the visual match),
// plus an OCR read of the bottom-left set/collector line (which pins the exact printing).
// Everything CV-heavy is client-side — the photo never leaves the browser; only the
// 32-byte fingerprints and the set line as read are later sent to the match endpoint.
//
// The card is auto-detected and perspective-warped to a fixed upright crop (see
// `lib/scan/detect`); capture revalidates the live lock at higher resolution and refuses
// clipped or unstable geometry. This file owns the camera lifecycle, the live detection loop
// and the capture sequence; the pieces they drive live beside `detect` in `lib/scan/`:
// `frameGrabber` (one video instant at two resolutions), `variantHasher` (fingerprints),
// `setLine` + `setLineReader` (OCR), `cardPresence` (hands-free signals) and `trackControls`
// (torch / focus).

export type CameraStatus = 'idle' | 'starting' | 'ready' | 'denied' | 'unavailable' | 'error'
export type CvStatus = 'loading' | 'ready' | 'fallback'

// Crop quality varies frame-to-frame on a hand-held card (focus, glare, the hold angle), so
// a capture pools a second frame a moment after the first: ~90 ms is long enough for the
// hand and the glare to have moved, and is hidden behind the set-line read that runs
// meanwhile. More frames measured no better. Each frame sends its 14 variants both ways up
// (see `variantHasher`) — an upside-down card is 112-136 bits from its reference, far
// outside the match radius of 96, so it can only be recognised by asking — which makes 56
// fingerprints, inside the match endpoint's cap of 64.
const BURST_FRAMES = 2
const BURST_SPACING_MS = 90

/** Long edge (px) the live frame is downscaled to for continuous detection — small
 * enough that OpenCV runs at a smooth few-fps, large enough for accurate corners. */
const DETECT_MAX = 640

/** How often the live detection loop runs (ms) — ~8 fps for a responsive outline. */
const DETECT_INTERVAL_MS = 120

/** While nothing is detected (and no prior narrows the search), the expensive fallback
 * passes (extra Canny bands + the Otsu segmentation retry) run only every Nth
 * consecutive miss: a cardless viewfinder is the scanner's dominant state, and the
 * fallbacks multiply a cardless tick's cost. The outline tracker's hold bridges a
 * lock that lands a tick or two later, so the cadence is invisible on screen. Ticks
 * that search a prior's small region of interest always run the full ladder. */
const FALLBACK_MISS_CADENCE = 3

/** With a prior, one consecutive ROI miss is tolerated before a full-frame retry —
 * the card usually just moved within (or slightly out of) the padded ROI. The
 * full-frame retry stays associated to the prior, so an unrelated object across the
 * frame can never take the lock over. */
const PRIOR_MISSES_BEFORE_FULL_FRAME = 1

/** Capture-time geometry must agree with the green lock before its crop is accepted. */
const CAPTURE_MEAN_DISTANCE = 0.05
const CAPTURE_MAX_CORNER_DISTANCE = 0.08
const CAPTURE_MIN_AREA_RATIO = 0.9
const CAPTURE_MAX_AREA_RATIO = 1.1
/** Adjacent burst frames should be much closer than an arbitrary catalog match. This is
 * deliberately far stricter than the server's 96-bit recognition radius: pooling two
 * identities is worse than dropping a useful-but-noisy later frame. */
const CAPTURE_SAME_CARD_MAX_DISTANCE = 32

/** Size of the crop the live loop hashes to notice that the card under a held lock has been
 * replaced — about the pixels a card has in the DETECT_MAX frame, and ~1 ms to make. */
const LIVE_W = 122
const LIVE_H = 170

/** Card width the foil-star strip is rendered at (from the native frame). */
const STAR_CARD_WIDTH = 1220

/** What one captured frame yields for the session. */
export interface ScanCapture {
  /** 256-bit perceptual hashes of the card for the match query — every frame's geometric
   * variants, then the same for the card turned 180°. They are contrast-equalised
   * (`lib/scan/equalizeGrid`), so they compare with the server's reference hashes, not with
   * a plain `phashFromRgba` of the same pixels; `[0]` is the first frame's unmodified
   * outline. The server scores a card on the closest few. At most 64, the endpoint's cap. */
  fingerprints: Uint8Array[]
  /** Plain hashes of the same frames' best-framed variants, both ways up. The server only
   * scores the printings it already found on these, to tell one artwork's reprints apart. */
  printingFingerprints: Uint8Array[]
  /** Raw OCR of the bottom-left collector/set line — the printing hint. */
  setText: string
  /** Whether a printed foil star was found on the card's info line (see `lib/scan/foilStar`).
   * False when OpenCV isn't loaded yet, the crop is too noisy, or the card prints no star. */
  foil: boolean
  /** Whether this card hadn't been captured yet (see `lib/scan/cardPresence`): false when
   * the same physical card is still in view from an earlier capture. */
  fresh: boolean
}

/** The tiny-print strips of a card, warped from the native frame for one way up. */
interface CardStrips {
  setLine: Pixels | null
  star: Pixels | null
}

export function useCardScanner(video: Ref<HTMLVideoElement | null>) {
  const status = ref<CameraStatus>('idle')
  const errorMessage = ref<string | null>(null)
  const facingMode = ref<'environment' | 'user'>('environment')
  /** Reads the set/collector line; owns the lazily loaded OCR worker. */
  const setLineReader = createSetLineReader()
  /** OpenCV readiness. Detection waits during ordinary warm-up and only enters the
   * lightweight fallback after an actual load failure. */
  const cvStatus = ref<CvStatus>('loading')
  /** True when the page going hidden released a live camera, so the idle state can say why
   * scanning stopped instead of looking like the camera dropped out on its own. Cleared by
   * the next start(). */
  const interrupted = ref(false)
  /** The card the live loop currently detects, as NORMALISED corners (0..1 of the frame),
   * or null when none is found — drives the on-screen outline and the capture crop. */
  const detectedQuad = ref<Quad | null>(null)
  // Owns lock acquisition and stability: a first detection stays tentative (no green)
  // until a consistent second confirms it, then the wrapped quadTracker smooths corner
  // noise, snaps on a real move, and bridges brief dropouts. Also the source of the
  // spatial prior the next tick searches around (see lib/scan/cardLock).
  const lock = createCardLock()
  // Whether the card in view is new and held still — the hands-free signals.
  const presence = createCardPresence()
  /** True once a card not captured yet has been locked and held still for ~half a second:
   * the moment to capture hands-free. False again as soon as a capture starts. */
  const autoReady = ref(false)
  /** True from a capture until its card has left, was replaced, or is given back with
   * `release()`. Unlike `detectedQuad` it survives a lost lock, and stopping the camera. */
  const capturedInView = ref(false)
  let capturing = false
  // The last outline a detection supported — where to look for a card the detector lost.
  let lastSeenQuad: Quad | null = null
  let lastShown: Quad | null = null
  const controls = createTrackControls()
  // Consecutive live-loop ticks with no raw detection — the counter behind the
  // fallback-pass cadence (a detection resets it, so a card that only a fallback pass
  // sees keeps being re-detected every tick while it stays in frame).
  let rawMisses = 0
  // Consecutive prior-ROI misses — after tolerating one, the tick retries full-frame
  // (still associated to the prior) in case the card moved out of the ROI.
  let priorMisses = 0

  let stream: MediaStream | null = null
  // Set once the composable's component unmounts, so a late async resolution disposes its
  // resource instead of touching a torn-down component.
  let disposed = false
  // Bumped by stop()/switchCamera()/unmount so an in-flight start() whose getUserMedia
  // resolves late can tell it was superseded and stop the now-orphaned stream (getUserMedia
  // has no cancellation) rather than going live on a dead component.
  let generation = 0
  // Reused scratch canvases — avoid churning DOM nodes per captured frame.
  const frames = createFrameGrabber()
  // Small canvas the live detection loop reads (downscaled to DETECT_MAX).
  const detectCanvas = typeof document !== 'undefined' ? document.createElement('canvas') : null

  // The loaded OpenCV runtime (null until ready), a guard so it's only loaded once, and
  // the live detection loop's timer.
  let cv: Awaited<ReturnType<typeof loadOpenCv>> | null = null
  let cvRequested = false
  let detectTimer: number | null = null

  function cameraSupported(): boolean {
    return typeof navigator !== 'undefined' && !!navigator.mediaDevices?.getUserMedia
  }

  async function attachStream() {
    const el = video.value
    if (el && stream && el.srcObject !== stream) {
      el.srcObject = stream
      // Autoplay can reject if the play() races the element mount; the stream still
      // attaches and metadata loads, so a rejection here is safe to swallow.
      try {
        await el.play()
      } catch {
        /* ignore */
      }
    }
  }

  // Reattach if the <video> mounts (or is replaced) after the stream is already live.
  watch(video, () => {
    void attachStream()
  })

  // The camera track ending on its own — permission revoked mid-session, device unplugged,
  // or the OS/another app reclaiming it — surfaces as an error and a teardown, rather than
  // leaving a live-looking viewport scanning a frozen/dead frame. (track.stop() does not
  // fire 'ended', so our own stop() won't re-enter here.)
  function onTrackEnded() {
    if (status.value !== 'ready' && status.value !== 'starting') return
    stop()
    status.value = 'error'
    errorMessage.value = 'The camera was disconnected. Start scanning again to retry.'
  }

  // The page stopped being visible — the phone's home button, the app switcher, another tab,
  // a screen lock, or the browser being closed. A camera the user can't see must not stay
  // open: the capture indicator keeps burning (and, to anyone looking at it, the app is
  // filming from the background), the stream keeps costing battery, and the detection loop's
  // timers are throttled to a crawl, so a resumed tab shows a stale, frozen viewfinder anyway.
  // stop() also bumps the generation, so a getUserMedia still in flight when the user left
  // stops its own orphaned stream rather than going live on a hidden page. Restarting is
  // deliberate (a tap) rather than automatic: permission is already granted, so re-opening the
  // camera on return would silently film a user who came back for something else.
  onPageHidden(() => {
    if (status.value !== 'ready' && status.value !== 'starting') return
    stop()
    interrupted.value = true
  })

  async function start(): Promise<void> {
    if (status.value === 'starting' || status.value === 'ready') return
    errorMessage.value = null
    interrupted.value = false
    if (!cameraSupported()) {
      status.value = 'unavailable'
      errorMessage.value =
        'Camera access needs a secure (HTTPS) connection and a supported browser.'
      return
    }
    const gen = ++generation
    status.value = 'starting'
    try {
      const media = await navigator.mediaDevices.getUserMedia({
        video: {
          facingMode: facingMode.value,
          width: { ideal: 1920 },
          height: { ideal: 1080 },
        },
        audio: false,
      })
      // Superseded while awaiting (stopped, camera switched, or unmounted): the stream we
      // just got is an orphan — stop its tracks and bail so the camera light goes off.
      if (gen !== generation || disposed) {
        for (const track of media.getTracks()) track.stop()
        return
      }
      stream = media
      for (const track of media.getVideoTracks()) track.addEventListener('ended', onTrackEnded)
      await attachStream()
      if (gen !== generation || disposed) {
        stop()
        return
      }
      status.value = 'ready'
      controls.attach(media.getVideoTracks()[0])
      // Warm the OCR worker so the first real scan isn't stalled behind the download.
      setLineReader.warm()
      // The scanner page starts warming OpenCV on mount. Retry here if that attempt failed;
      // detection waits for the normal warm-up and only degrades after an actual load failure.
      ensureCv()
      startDetectLoop()
    } catch (err) {
      if (gen !== generation) return // superseded — don't clobber a newer state
      stream = null
      const name = err instanceof DOMException ? err.name : ''
      if (name === 'NotAllowedError' || name === 'SecurityError') {
        status.value = 'denied'
        errorMessage.value =
          'Camera permission was denied. Allow camera access in your browser to scan.'
      } else if (
        name === 'NotFoundError' ||
        name === 'DevicesNotFoundError' ||
        name === 'OverconstrainedError'
      ) {
        status.value = 'unavailable'
        errorMessage.value = 'No camera was found on this device.'
      } else {
        status.value = 'error'
        errorMessage.value = 'Could not start the camera. Please try again.'
      }
    }
  }

  function stop(): void {
    // Invalidate any in-flight start() so its late getUserMedia resolution cleans itself up.
    generation++
    stopDetectLoop()
    controls.detach()
    frames.release()
    if (stream) {
      for (const track of stream.getTracks()) {
        track.removeEventListener('ended', onTrackEnded)
        track.stop()
      }
      stream = null
    }
    const el = video.value
    if (el) el.srcObject = null
    // Keep a terminal denied/unavailable/error state visible; otherwise return to idle.
    if (status.value === 'ready' || status.value === 'starting') status.value = 'idle'
  }

  async function switchCamera(): Promise<void> {
    facingMode.value = facingMode.value === 'environment' ? 'user' : 'environment'
    // Restart while the camera is live OR still coming up: a tap during the (slow, on mobile)
    // 'starting' window must still take effect, or facingMode desyncs from the live camera.
    // stop() bumps the generation (so the in-flight start()'s late getUserMedia self-cleans)
    // and flips 'starting' → 'idle', so this start() passes its guard and re-reads facingMode.
    if (status.value === 'ready' || status.value === 'starting') {
      stop()
      await start()
    }
  }

  /** Scale a normalised quad (0..1) up to the pixel coords of a `w`×`h` frame. */
  function denormalizeQuad(quad: Quad, w: number, h: number): Quad {
    return quad.map((p) => ({ x: p.x * w, y: p.y * h })) as Quad
  }

  // Warm the OpenCV runtime once. A failed load still leaves the basic detector available,
  // but the degraded mode is explicit and the next camera start retries it.
  function ensureCv(): void {
    if (cv || cvRequested) return
    cvRequested = true
    cvStatus.value = 'loading'
    loadOpenCv()
      .then((loaded) => {
        if (!disposed) {
          cv = loaded
          cvStatus.value = 'ready'
        }
      })
      .catch((err) => {
        cvRequested = false // allow a retry on the next start
        if (!disposed) {
          cvStatus.value = 'fallback'
          console.warn('OpenCV failed to load; using basic card detection', err)
        }
      })
  }

  // One live-detection step: downscale the current frame and find the card's corners,
  // updating `detectedQuad` (normalised) so the outline tracks the card. OpenCV when
  // loaded, else the lightweight detector. Runs on a timer while the camera is live.
  //
  // With a prior (a tentative or locked card), only a padded region of interest around
  // it is read and searched, in tracking mode: clutter outside the ROI vanishes from
  // the search — the busy-background lock keeps holding — and the smaller crop is
  // cheap enough to always run the full detection ladder. Without a prior, the full
  // frame is searched in acquisition mode (guide-weighted, ambiguity-rejecting), with
  // the expensive fallback passes on a cadence of misses.
  function detectFrame(): void {
    const el = video.value
    if (!detectCanvas || status.value !== 'ready' || !el) return
    // The normal warm-up is not a detection mode: avoid burning camera/canvas work or
    // advancing tracker state until the full detector is ready (or has genuinely failed).
    if (cvStatus.value === 'loading') return
    const vw = el.videoWidth
    const vh = el.videoHeight
    if (!vw || !vh) return
    const scale = Math.min(1, DETECT_MAX / Math.max(vw, vh))
    const dw = Math.max(1, Math.round(vw * scale))
    const dh = Math.max(1, Math.round(vh * scale))
    detectCanvas.width = dw
    detectCanvas.height = dh
    const ctx = detectCanvas.getContext('2d', { willReadFrequently: true })
    if (!ctx) return
    ctx.drawImage(el, 0, 0, dw, dh)
    let raw: Quad | null
    if (cv) {
      const prior = lock.prior()
      if (prior) {
        const roi = priorSearchWindow(prior, dw, dh)
        raw = detectCardQuadCv(cv, ctx.getImageData(roi.x, roi.y, roi.width, roi.height), {
          window: roi,
          select: { mode: 'tracking', prior },
          fallbackPasses: true,
        })
        if (!raw && priorMisses >= PRIOR_MISSES_BEFORE_FULL_FRAME) {
          raw = detectCardQuadCv(cv, ctx.getImageData(0, 0, dw, dh), {
            select: { mode: 'tracking', prior },
            fallbackPasses: false,
          })
        }
        priorMisses = raw ? 0 : priorMisses + 1
      } else {
        // Just dropped out of prior mode (lock lost/invalidated): restart the miss
        // cadence so the first cold acquisition tick gets the full ladder instead of
        // inheriting a stale count from ROI ticks that never used it.
        if (priorMisses > 0) rawMisses = 0
        priorMisses = 0
        raw = detectCardQuadCv(cv, ctx.getImageData(0, 0, dw, dh), {
          select: { mode: 'acquisition', guide: guideTarget(dw, dh) },
          fallbackPasses: rawMisses % FALLBACK_MISS_CADENCE === 0,
        })
      }
    } else {
      const image = ctx.getImageData(0, 0, dw, dh)
      const q = detectCardQuad(toGray(image.data, dw, dh), dw, dh)
      raw = q ? (q.map((p) => ({ x: p.x / dw, y: p.y / dh })) as Quad) : null
    }
    rawMisses = raw ? 0 : rawMisses + 1
    const nowMs = performance.now()
    const shown = lock.update(raw, nowMs)
    // The tracker hands back the very same quad while it bridges a dropout (or refuses an
    // outlier), and a new one whenever a detection moved it.
    // (Compared outside `detectedQuad`, whose deep ref would hand back a proxy.)
    const supported = shown !== null && shown !== lastShown
    lastShown = shown
    detectedQuad.value = shown
    if (supported) lastSeenQuad = shown
    const watched = presence.needsHash() ? (raw ? supported && shown : lastSeenQuad) : null
    presence.observe({
      nowMs,
      outline: shown,
      detected: raw !== null,
      supported,
      hash: watched ? hashLive(ctx, watched, dw, dh) : null,
    })
    updatePresence()
  }

  function updatePresence(): void {
    autoReady.value = !capturing && status.value === 'ready' && presence.ready()
    capturedInView.value = !presence.fresh()
  }

  /** Un-consume the card in view: what was captured of it wasn't used. It counts as a card not
   * captured yet again, so `autoReady` rises once it has been held still anew. */
  function release(): void {
    presence.release()
    updatePresence()
  }

  /** Fingerprint what the live frame shows inside a normalised quad. */
  function hashLive(
    context: CanvasRenderingContext2D,
    quad: Quad,
    width: number,
    height: number,
  ): Uint8Array {
    const corners = denormalizeQuad(quad, width, height)
    const frame = context.getImageData(0, 0, width, height)
    return phashFromRgba(
      warpToRect(frame.data, width, height, corners, LIVE_W, LIVE_H),
      LIVE_W,
      LIVE_H,
    )
  }

  // A chained timeout, not an interval: a detection tick that overruns its budget on a
  // slow device must delay the next tick rather than queue back-to-back callbacks. The
  // finally keeps the chain alive through a transiently throwing tick (a mid-resize
  // getImageData, an OpenCV hiccup) — like setInterval, one bad frame must not
  // silently freeze the outline for the rest of the session.
  function scheduleDetect(): void {
    detectTimer = window.setTimeout(() => {
      try {
        detectFrame()
      } finally {
        if (detectTimer !== null) scheduleDetect()
      }
    }, DETECT_INTERVAL_MS)
  }
  function startDetectLoop(): void {
    if (detectTimer !== null) return
    scheduleDetect()
  }
  function stopDetectLoop(): void {
    if (detectTimer !== null) {
      clearTimeout(detectTimer)
      detectTimer = null
    }
    lock.reset()
    rawMisses = 0
    priorMisses = 0
    detectedQuad.value = null
    presence.interrupted()
    updatePresence()
  }

  /** Read one current video frame at the bounded capture resolution. */
  function readFrame(): ImageData | null {
    const el = video.value
    return status.value === 'ready' && el ? frames.grab(el) : null
  }

  /** Detect a fresh normalised quad on the capture-resolution frame. With a prior (the
   * live lock, or the previous accepted burst quad), the search runs prior-associated
   * capture selection over the prior's region of interest first, retrying full-frame —
   * so whatever pass produced the live lock on a busy background is reproducible here,
   * and an unassociated rectangle elsewhere in the frame can never be "the card". */
  function detectCaptureQuad(frame: ImageData, prior: Quad | null): Quad | null {
    if (cv) {
      if (prior) {
        const roi = priorSearchWindow(prior, frame.width, frame.height)
        return (
          detectCardQuadCv(cv, cropImageData(frame, roi), {
            window: roi,
            select: { mode: 'capture', prior },
            fallbackPasses: true,
          }) ??
          detectCardQuadCv(cv, frame, { select: { mode: 'capture', prior }, fallbackPasses: true })
        )
      }
      return detectCardQuadCv(cv, frame, { fallbackPasses: true })
    }
    const quad = detectCardQuad(
      toGray(frame.data, frame.width, frame.height),
      frame.width,
      frame.height,
    )
    return quad
      ? (quad.map((point) => ({
          x: point.x / frame.width,
          y: point.y / frame.height,
        })) as Quad)
      : null
  }

  function captureQuadAgrees(tracked: Quad, candidate: Quad): boolean {
    const trackedArea = quadArea(tracked)
    if (trackedArea <= 0) return false
    const areaRatio = quadArea(candidate) / trackedArea
    const metrics = cornerMetrics(tracked, candidate)
    return (
      metrics.mean <= CAPTURE_MEAN_DISTANCE &&
      metrics.max <= CAPTURE_MAX_CORNER_DISTANCE &&
      areaRatio >= CAPTURE_MIN_AREA_RATIO &&
      areaRatio <= CAPTURE_MAX_AREA_RATIO
    )
  }

  function invalidateLock(): void {
    lock.reset()
    // Fresh acquisition deserves a fresh cadence — the very next tick may need the
    // fallback bands to re-find the card the capture just distrusted.
    rawMisses = 0
    priorMisses = 0
    detectedQuad.value = null
  }

  /** Cut the tiny-print strips out of the native frame, for the card as it lies or — with
   * its corners relabelled — as if it were upside down. */
  function cutStrips(native: PixelSource, quad: Quad): CardStrips {
    const setLine = warpCardRegion(native, quad, SET_REGION, SET_LINE_CARD_WIDTH)
    return {
      setLine: setLine && enhanceForOcr(setLine),
      star: cv ? warpCardRegion(native, quad, STAR_REGION, STAR_CARD_WIDTH) : null,
    }
  }

  // Look for the printed foil star. OpenCV-only and best-effort: a not-yet-loaded runtime, a
  // missing strip, or any detector error just means "no star" (a regular copy), never a throw
  // on the capture path.
  function hasFoilStar(strip: Pixels | null): boolean {
    if (!cv || !strip) return false
    try {
      // The loaded runtime is fully-featured; opencvDetect's `Cv` types only the calls it
      // makes, so widen it to the (larger) surface detectFoilStarInStrip needs.
      const runtime = cv as unknown as Parameters<typeof detectFoilStarInStrip>[0]
      return detectFoilStarInStrip(runtime, strip)
    } catch {
      return false
    }
  }

  function pause(ms: number): Promise<void> {
    return new Promise((resolve) => setTimeout(resolve, Math.max(0, ms)))
  }

  /** A full capture for committing a match: validate the green lock at capture resolution,
   * include only burst frames that remain the same card, and OCR the validated first frame.
   * Null means the first frame became clipped or no longer agrees with the displayed lock;
   * the card then has to be held steady again before `autoReady` returns.
   *
   * `sameCardOnly` is for a second look at the card last captured: if another one has taken its
   * place (or none was captured) it answers null and leaves that card alone — not consumed, and
   * free to be offered by `autoReady`. */
  async function capture(options: { sameCardOnly?: boolean } = {}): Promise<ScanCapture | null> {
    const sameCardOnly = options.sameCardOnly === true
    if (sameCardOnly && presence.fresh()) return null
    capturing = true
    updatePresence()
    try {
      const captured = await captureLocked(sameCardOnly)
      if (!captured) presence.rejected()
      return captured
    } finally {
      capturing = false
      updatePresence()
    }
  }

  async function captureLocked(sameCardOnly: boolean): Promise<ScanCapture | null> {
    const tracked = detectedQuad.value
    const el = video.value
    const startedAt = performance.now()
    const first = status.value === 'ready' && el ? frames.grabWithNative(el) : null
    if (!tracked || !first) return null
    const firstQuad = detectCaptureQuad(first.frame, tracked)
    if (!firstQuad || !captureQuadAgrees(tracked, firstQuad)) {
      invalidateLock()
      return null
    }

    // Everything the native frame is needed for happens before the first await: its canvas
    // is reused, and the strips must show the same instant the quad was validated on.
    const upright = cutStrips(first.native, firstQuad)
    const turned = cutStrips(first.native, flipQuad(firstQuad))
    const hashes = hashFrame(first.frame, firstQuad)
    if (!hashes) return null
    const [reference] = hashes.plain
    // The live loop needs a few ticks to call a card replaced; this frame may show it already.
    if (sameCardOnly && !presence.shows(reference)) return null
    // From here the capture always succeeds. Consume the card now rather than at the end,
    // so a replacement dropped while the burst and OCR run is noticed as one.
    const fresh = presence.fresh()
    presence.captured(hashes.plain)
    updatePresence()

    // The worker thread reads the line while this thread hashes the burst.
    const reading = readEitherWay(async (flipped) => {
      const strip = (flipped ? turned : upright).setLine
      return strip ? setLineReader.read(strip) : ''
    })

    let burstPrior = firstQuad
    for (let f = 1; f < BURST_FRAMES; f++) {
      await pause(startedAt + f * BURST_SPACING_MS - performance.now())
      const frame = readFrame()
      if (!frame) break
      // ROI around the previous accepted quad; agreement stays anchored to the FIRST
      // quad so small per-frame drift cannot accumulate across the burst.
      const quad = detectCaptureQuad(frame, burstPrior)
      if (!quad || !captureQuadAgrees(firstQuad, quad)) break
      burstPrior = quad
      const pooled = hashFrame(
        frame,
        quad,
        (plain) => hamming(reference, plain) <= CAPTURE_SAME_CARD_MAX_DISTANCE,
      )
      if (!pooled) break
      hashes.upright.push(...pooled.upright)
      hashes.flipped.push(...pooled.flipped)
      hashes.printing.push(...pooled.printing)
    }

    const { text, flipped } = await reading
    return {
      fingerprints: [...hashes.upright, ...hashes.flipped],
      printingFingerprints: hashes.printing,
      setText: text,
      // The star sits on the same line, so it is read from whichever way up the line was.
      foil: hasFoilStar((flipped ? turned : upright).star),
      fresh,
    }
  }

  // `/scan` is a dedicated scanner route, so begin the essential detector download as soon as
  // the page mounts. This overlaps the large payload with the user's reading/permission time
  // instead of starting it only after the camera is already live.
  ensureCv()

  onBeforeUnmount(() => {
    disposed = true
    stop()
    setLineReader.dispose()
  })

  return {
    status,
    errorMessage,
    facingMode,
    ocrLoading: setLineReader.loading,
    cvStatus,
    interrupted,
    detectedQuad,
    autoReady,
    capturedInView: readonly(capturedInView),
    torchSupported: controls.torchSupported,
    torchOn: controls.torchOn,
    toggleTorch: controls.toggleTorch,
    start,
    stop,
    switchCamera,
    capture,
    release,
  }
}
