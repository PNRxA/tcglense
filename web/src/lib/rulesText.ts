// Finding cross-references inside Comprehensive Rules text — "See rule 702.19, “Trample.”",
// "rules 601.2b and 601.2f–h", "section 4" — so the rule pages can link them.
//
// Conservative by design: a number is a reference only when the word "rule(s)" or
// "section(s)" sits right before it (or before the list it continues — "rules 716, 721, and
// 723"). The CR is full of numbers that are not rules ("20 life", "seven cards", "613.1a–g"
// inside running prose without "rule"), and a wrong link tells the reader something false,
// while a missed one costs nothing — the number is still there to type into the search box.
//
// Pure and side-effect free, so it unit-tests without mounting anything — same posture as
// `lib/keywords.ts`' keyword matcher. `components/rules/RuleText.vue` renders the segments
// (no `v-html`).

/** One run of rule text: plain, or a reference to the rule `number` (`702.19b`, `613`, or a
 * section `4`). A link segment's `text` is exactly the number as written. */
export interface RuleTextSegment {
  text: string
  number?: string
}

/** "rule", "rules", "section", "sections" as a whole word, then the space before the number. */
const TRIGGER_RE = /\b(rules?|sections?)(\s+)/gi

/** A rule number: a three-digit rule (100–999), optionally a subrule (`.19`) and up to two
 * letters (`702.19b`, `704.5aa`). Matched greedily and checked by hand afterwards (see
 * `readNumber`) so a backtrack can never shorten `702.19bxy` into a bogus `702`. */
const RULE_NUMBER_RE = /[1-9]\d{2}(?:\.\d+[a-z]*)?/y

/** A section number: one digit, 1–9. */
const SECTION_NUMBER_RE = /[1-9]/y

/** The tail of a range written after a number — `–h` in `601.2f–h`, `–8` in `119.7–8`,
 * `-d` in `510.1c-d`. Kept as plain text: the link goes to where the range starts. */
const RANGE_TAIL_RE = /[–-](?:\d+(?:\.\d+)?[a-z]?|[a-z])\b/y

/** What joins one number of a list to the next: `, `, `, and `, ` and `, ` or `. */
const LIST_SEPARATOR_RE = /,\s+(?:and\s+|or\s+)?|\s+(?:and|or)\s+/y

/** Read a number of the trigger's kind at `at`, or `null` when there isn't a clean one. */
function readNumber(text: string, at: number, section: boolean): string | null {
  const re = section ? SECTION_NUMBER_RE : RULE_NUMBER_RE
  re.lastIndex = at
  const match = re.exec(text)
  if (!match) return null
  const value = match[0]
  const end = at + value.length
  const after = text[end] ?? ''
  if (section) {
    // `section 4` but not `section 40` or `section 4.2` (not a section number).
    if (/\d/.test(after) || (after === '.' && /\d/.test(text[end + 1] ?? ''))) return null
    return value
  }
  // Any word character right after (an upper-case letter, a third letter, `_`) means this
  // isn't a rule number we recognise. Two letters at most: `704.5aa` is real, `a`–`zz`.
  if (/\w/.test(after)) return null
  const letters = /[a-z]*$/.exec(value)?.[0] ?? ''
  if (letters.length > 2) return null
  return value
}

/** Match a sticky regex at `at`, returning the matched text or `null`. */
function readSticky(re: RegExp, text: string, at: number): string | null {
  re.lastIndex = at
  const match = re.exec(text)
  return match ? match[0] : null
}

/**
 * Split rule text into plain runs and rule-number references.
 *
 * Joining every segment's `text` gives back the input exactly. A reference's `number` is the
 * number as written, which is also the canonical form the API's lookup takes.
 */
export function splitRuleRefs(text: string): RuleTextSegment[] {
  const segments: RuleTextSegment[] = []
  let plainFrom = 0

  const pushPlain = (to: number) => {
    if (to > plainFrom) segments.push({ text: text.slice(plainFrom, to) })
  }

  TRIGGER_RE.lastIndex = 0
  let trigger: RegExpExecArray | null
  while ((trigger = TRIGGER_RE.exec(text))) {
    const section = trigger[1]!.toLowerCase().startsWith('section')
    let at = trigger.index + trigger[0].length
    const links: { start: number; number: string }[] = []

    let number = readNumber(text, at, section)
    while (number) {
      links.push({ start: at, number })
      at += number.length
      // A range's tail (`–h`) is plain text; the list may carry on after it.
      at += readSticky(RANGE_TAIL_RE, text, at)?.length ?? 0
      const separator = readSticky(LIST_SEPARATOR_RE, text, at)
      if (!separator) break
      number = readNumber(text, at + separator.length, section)
      // A separator not followed by a number (`rules 608.3a and b are …`) ends the list
      // before the separator, which stays plain.
      if (number) at += separator.length
    }

    for (const link of links) {
      pushPlain(link.start)
      segments.push({ text: link.number, number: link.number })
      plainFrom = link.start + link.number.length
    }
    // Carry on scanning after what this list consumed, so a number in it is never
    // re-read as the start of another reference.
    TRIGGER_RE.lastIndex = Math.max(TRIGGER_RE.lastIndex, at)
  }
  pushPlain(text.length)
  return segments
}
