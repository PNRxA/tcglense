import type { Card } from '@/lib/api'
import { normalizeCollectorNumber, type SetHint } from './ocr'
import { canonical, levenshtein } from './similarity'

// Pick which printing a scan resolved to. Pure + unit-tested so the (tiered) matching
// rules are verifiable without a camera. The caller falls back to its own default (the
// newest printing) when this returns null.
//
// Two independent signals arrive per capture, and they are *not* interchangeable:
//
// * the **visual** ranking — the fingerprint match's ranked printings, which is the only
//   signal that can tell a card's treatments apart (normal vs borderless vs full-art);
// * the **OCR'd set line** — the only signal that can tell two printings with the *same*
//   art apart (a reprint carries identical art in a different set).
//
// So the visual ranking decides which artwork, and the set line only ever disambiguates
// among printings the fingerprint could not separate. Ranking the other way round is what
// used to surface a wildly different art as the top pick: a set-code-only hint resolved to
// "the newest printing in that set", and printings within one set share a release date and
// a name, so that ordering tiebreaks on the row id — i.e. an arbitrary treatment.

/** Most edits we'll forgive in an OCR'd set code before refusing to guess. Set codes are
 * 3-5 chars, so a single wrong glyph (O/0, I/1, S/5…) is distance 1; more is too risky. */
const MAX_SET_CODE_EDITS = 1

/**
 * How much worse (in Hamming bits of the 256-bit fingerprint) a printing may rank than the
 * closest visual match and still count as "the fingerprint can't separate these".
 *
 * A photo's distance to every reference is dominated by capture noise (glare, focus,
 * residual skew) that is common to all candidates, so the *gap* between two candidates is
 * the part that carries information. Printings of the same artwork sit within a few bits
 * of each other (they differ only in the set symbol and info line, which barely register in
 * a 16×16 DCT), while a genuinely different artwork lands tens of bits away. This threshold
 * is well above the former but far below the latter, so the set line still arbitrates
 * between same-art reprints while it can no longer overrule a clear visual verdict.
 */
const VISUAL_TIE_BITS = 16

/** One printing the visual scan ranked: its catalog id and Hamming distance to the scanned
 * card (smaller is closer). The narrow shape — rather than the API's `ScanMatch` — keeps
 * these rules testable without building whole card payloads. Callers pass these **nearest
 * first**, as {@link printingRanks} does; that order settles exact distance ties. */
export interface VisualRank {
  id: string
  distance: number
}

/**
 * How much worse (in Hamming bits) than the best match a candidate may rank and still take
 * the card's *identity* on the strength of its set line.
 *
 * Two unrelated 256-bit fingerprints differ by about 128 bits (σ ≈ 8), and the server only
 * returns candidates within its radius (96 by default). A clear scan puts the right card at
 * 60 or less, so a misread digit would have to key a card within 84 bits by chance to steal the
 * name — far out in that tail. A weak scan (glare, blur) is the case worth helping: the right
 * card lands just behind whichever stranger happened to win, well inside this gap. It is
 * wider than {@link VISUAL_TIE_BITS} because that one separates two artworks of a card already
 * identified, while here two independent reads (a set *and* a number) both have to agree.
 */
const IDENTITY_GAP_BITS = 24

/** One candidate the visual scan ranked — structurally the API's `ScanMatch`. */
export interface ScanCandidate {
  card: Card
  distance: number
  /** The same card judged on the capture's plain hashes; see {@link printingRanks}. */
  printing_distance?: number | null
}

/**
 * How close (in Hamming bits) a card's nearest printing must come on the plain hashes for them
 * to order its printings.
 *
 * `distance` comes from contrast-equalised hashes, which find the right *card* through glare
 * and shade but wash out the faint differences between printings of one artwork. Plain hashes
 * keep those while the picture is good; a poor picture pushes every printing far out, and there
 * the equalised order is the better one. Chosen on simulated scans, where anything from 35 to
 * 55 does about as well.
 */
const CLEAR_PRINTING_BITS = 45

/**
 * The scanned printings of the card called `name`, closest first — on the plain hashes when
 * they are clear, else in the scan's own order. One scale for the whole list, never a mix.
 */
export function printingRanks(matches: readonly ScanCandidate[], name: string): VisualRank[] {
  const own = matches.filter((match) => match.card.name === name)
  const plain = own.map((match) => ({
    id: match.card.id,
    distance: match.printing_distance ?? Infinity,
  }))
  const scored = plain.every((rank) => rank.distance < Infinity)
  if (scored && plain.some((rank) => rank.distance <= CLEAR_PRINTING_BITS)) {
    // A stable sort: equal distances keep the scan's order.
    return plain.sort((a, b) => a.distance - b.distance)
  }
  return own.map(({ card, distance }) => ({ id: card.id, distance }))
}

/** Whether the hint names this printing outright: the same set code, letter for letter, and
 * the same collector number (zero padding aside). No near-miss codes — callers use this to act
 * across names or printings, where the set of possible codes isn't a small closed one. */
function keyedBy(card: Card, hint: SetHint): boolean {
  if (!hint.setCode || !hint.collectorNumber) return false
  return (
    card.set_code.toUpperCase() === hint.setCode.toUpperCase() &&
    normalizeCollectorNumber(card.collector_number) ===
      normalizeCollectorNumber(hint.collectorNumber)
  )
}

/**
 * Which candidate says what card this is. The closest visual match, unless the set line
 * exactly keys (set code + collector number) one other candidate that ranks within
 * {@link IDENTITY_GAP_BITS} of it. A set code alone never changes the name — every card in the
 * set shares it. `matches` is the scan's own nearest-first answer.
 */
export function matchIdentity<T extends ScanCandidate>(
  matches: readonly T[],
  hint: SetHint,
): T | null {
  const best = matches[0]
  if (!best) return null
  const keyed = matches.filter((match) => keyedBy(match.card, hint))
  const [only] = keyed
  if (keyed.length !== 1 || !only) return best
  return only.distance - best.distance <= IDENTITY_GAP_BITS ? only : best
}

/**
 * Least lead (in Hamming bits) the chosen card needs over the nearest card of *another* name to
 * be believed. Distance alone says little — a card missing from the index still finds some
 * neighbour within the server's radius — but that neighbour rarely leads the next stranger:
 * measured on 469 simulated scans, a lead of 6 accepts 97.7% of them, none wrong, and only 4.6% of
 * cards the index doesn't hold.
 */
const CONFIDENT_LEAD_BITS = 6

/**
 * Whether the chosen match should be checked by the user: another card looks about as close, and
 * the set line doesn't exactly key the chosen one. Printings of the same name don't count
 * against it, and with no other name in the list there is nothing to confuse it with.
 */
export function isUncertain(
  matches: readonly ScanCandidate[],
  chosen: ScanCandidate,
  hint: SetHint,
): boolean {
  if (keyedBy(chosen.card, hint)) return false
  let own = chosen.distance
  let other = Infinity
  for (const { card, distance } of matches) {
    if (card.name === chosen.card.name) own = Math.min(own, distance)
    else other = Math.min(other, distance)
  }
  return other - own < CONFIDENT_LEAD_BITS
}

/** What a second look at a card of the same name has to go on. */
export interface RescanEvidence {
  /** The printing on screen. */
  selectedId: string
  /** The printings of the card loaded so far. */
  prints: Card[]
  hint: SetHint
  /** This capture's ranked matches, nearest first (any name). */
  matches: readonly ScanCandidate[]
  /** The card's name. */
  name: string
  /** An earlier scan ranked the printing on screen, so the server is known to hold its
   * fingerprint. Only then does its absence from `matches` say anything. */
  selectedRanked?: boolean
}

/**
 * Whether a capture of *another* physical card with the same name clearly shows a different
 * printing from the one on screen. Clearly means one of:
 *
 * - the set line exactly keys another printing, and the fingerprint doesn't contradict it;
 * - the fingerprint ranks another printing closer by more than a tie (different artwork) —
 *   including when the one on screen fell off the ranked list altogether, which is what
 *   usually happens to a different artwork: the server only answers its nearest few.
 *
 * Anything less — a set code alone, two printings of one artwork — is false: identical copies
 * jitter between same-art reprints from one capture to the next.
 */
export function showsOtherPrinting(evidence: RescanEvidence): boolean {
  const { selectedId, prints, hint, matches, name, selectedRanked } = evidence
  const own = matches.filter((match) => match.card.name === name)
  const known = [...prints]
  for (const { card } of own) if (!known.some((c) => c.id === card.id)) known.push(card)
  // The scan's own distances, not `printingRanks`: the plain hashes tell reprints apart better,
  // but jitter enough between two captures to call an identical copy another printing.
  const visual = own.map(({ card, distance }) => ({ id: card.id, distance }))

  const resolved = matchPrinting(known, hint, visual)
  if (!resolved || resolved.id === selectedId) return false
  if (keyedBy(resolved, hint)) return true
  const best = visual[0]
  const selected = visual.find((rank) => rank.id === selectedId)
  if (!best) return false
  const distance = selected?.distance ?? (selectedRanked ? unlistedDistance(matches, hint) : null)
  return distance !== null && distance - best.distance > VISUAL_TIE_BITS
}

/** The least distance an indexed printing missing from the list can have: whether the count or
 * the radius cut it off, it is no closer than the last row. A row the server appended for the
 * set line sits past that cut, and can only be the last one of a scan that sent a full hint. */
function unlistedDistance(matches: readonly ScanCandidate[], hint: SetHint): number | null {
  const ranked = hint.setCode && hint.collectorNumber ? matches.slice(0, -1) : matches
  return ranked[ranked.length - 1]?.distance ?? null
}

/** How much of the set line was read: nothing, the set, or the exact printing. */
export function hintStrength(hint: SetHint): number {
  if (!hint.setCode) return 0
  return hint.collectorNumber ? 2 : 1
}

/** A printing paired with the distance the scan ranked it at. */
interface RankedPrinting {
  card: Card
  distance: number
}

/**
 * The set code among *these* printings that the OCR'd `code` most likely is, or null. The
 * candidate set is tiny and closed (one card's own printings), so a near-match is safe to
 * trust — but only when it's unambiguous: if two codes tie for closest, we don't guess.
 * Returns the printing's actual (uppercased) code so the caller can re-key exactly.
 */
function nearestSetCode(code: string, prints: Card[]): string | null {
  const target = canonical(code)
  let best: string | null = null
  let bestDist = MAX_SET_CODE_EDITS + 1
  let tied = false
  const seen = new Set<string>()
  for (const card of prints) {
    const actual = card.set_code.toUpperCase()
    if (seen.has(actual)) continue
    seen.add(actual)
    const dist = levenshtein(target, canonical(actual))
    if (dist < bestDist) {
      bestDist = dist
      best = actual
      tied = false
    } else if (dist === bestDist) {
      tied = true
    }
  }
  return best && bestDist <= MAX_SET_CODE_EDITS && !tied ? best : null
}

/** The set code to key an OCR hint against: the exact one if a printing has it, else the
 * closest unambiguous near-match (an OCR glyph slip), else null. */
function resolveSet(code: string, prints: Card[]): string | null {
  const hasExact = prints.some((card) => card.set_code.toUpperCase() === code)
  return hasExact ? code : nearestSetCode(code, prints)
}

/** These printings that the scan actually ranked, closest first. Printings the scan did not
 * rank are absent (not "infinitely far"): a missing fingerprint is no evidence either way.
 *
 * Walks `visual`, not `prints` — with a stable sort, equal distances then keep the scan's
 * order rather than the printings listing's. That matters precisely for the treatments this
 * whole module exists to separate: two printings of one artwork routinely tie exactly, and
 * resolving that tie by listing position would hand the pick straight back to the arbitrary
 * row order. */
function rankVisually(prints: Card[], visual: readonly VisualRank[]): RankedPrinting[] {
  if (!visual.length) return []
  const byId = new Map(prints.map((card) => [card.id, card]))
  return visual
    .flatMap((rank) => {
      const card = byId.get(rank.id)
      return card ? [{ card, distance: rank.distance }] : []
    })
    .sort((a, b) => a.distance - b.distance)
}

/** Whether `candidate` is close enough to the best-ranked printing that the fingerprint
 * can't be said to prefer one over the other. */
function visuallyTied(candidate: RankedPrinting, best: RankedPrinting): boolean {
  return candidate.distance - best.distance <= VISUAL_TIE_BITS
}

/**
 * The printing a scan resolved to, or null to fall back to the caller's default.
 *
 * `visual` is the capture's ranked fingerprint matches (any that aren't printings of this
 * card are simply ignored); omit it and the rules degrade to the OCR-only behaviour.
 *
 * - Set code **and** collector number is an exact key (the collector number is unique
 *   within a set, and distinguishes a set's treatments from each other), so it wins — the
 *   one exception being a printing the fingerprint ranked *far* worse than another of this
 *   card's printings, which is a misread digit rather than the card in front of the lens.
 *   Rejecting the number keeps the set code: they're separate tokens, and the number is the
 *   flakier read, so the rest of the rules still run with the set in hand.
 * - Otherwise the visually closest printing wins, with the set code breaking ties: among
 *   printings the fingerprint can't separate, one from the OCR'd set is preferred. A set
 *   code can no longer promote a printing the fingerprint clearly ranked worse.
 * - A set code whose printings the scan never ranked keeps its old meaning (the first
 *   printing in that set): there's no visual evidence to weigh it against — the index can
 *   legitimately not carry that printing yet — so the direct read of the card stands.
 * - A set code that's one glyph off (NE0 -> NEO) is rescued the same way, but only when
 *   exactly one of this card's printings' codes is that close — a near-miss on the tiny
 *   closed set of real printings, not a guess across the whole catalog.
 * - With neither signal (no hint and nothing ranked) it returns null: too ambiguous to
 *   auto-pick, so the caller's newest-printing default stands.
 */
export function matchPrinting(
  prints: Card[],
  hint: SetHint,
  visual: readonly VisualRank[] = [],
): Card | null {
  if (!prints.length) return null
  const code = hint.setCode?.toUpperCase()
  const number = hint.collectorNumber ? normalizeCollectorNumber(hint.collectorNumber) : undefined
  const set = code ? resolveSet(code, prints) : null

  const ranked = rankVisually(prints, visual)
  const best = ranked[0] ?? null

  // An exact set + collector number keys one printing outright. It only loses to the
  // fingerprint when that keyed printing was itself ranked and lost by more than a tie —
  // the scanned card can't look markedly less like its own reference than like another
  // printing's, so a digit was misread. Discarding the *number* must not discard the set
  // code with it: the two are read as separate tokens and the number is the flakier one
  // (tiny glyphs, no checksum), so a rejected number falls through to the set-code tier
  // rather than short-circuiting to the best rank — otherwise noise on the number could
  // move the pick to a different set than the one printed on the card.
  if (set && number) {
    const exact = prints.find(
      (card) =>
        card.set_code.toUpperCase() === set &&
        normalizeCollectorNumber(card.collector_number) === number,
    )
    if (exact) {
      const keyed = ranked.find((entry) => entry.card.id === exact.id)
      if (!best || !keyed || visuallyTied(keyed, best)) return exact
    }
  }

  if (!best) {
    // Nothing ranked: the OCR'd set line is all there is (its original behaviour).
    return set ? (prints.find((card) => card.set_code.toUpperCase() === set) ?? null) : null
  }

  if (set) {
    const inSet = ranked.find((entry) => entry.card.set_code.toUpperCase() === set)
    // The set line arbitrates only among printings the fingerprint couldn't separate.
    if (inSet) return visuallyTied(inSet, best) ? inSet.card : best.card
    // Nothing from the hinted set was ranked at all — no visual evidence for or against it,
    // so keep trusting the read of the card itself.
    return prints.find((card) => card.set_code.toUpperCase() === set) ?? best.card
  }

  return best.card
}
