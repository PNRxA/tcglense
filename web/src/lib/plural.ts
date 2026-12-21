// The one counted-noun helper: "1 card", "3 gaps", "2,500 combos". The count is grouped en-US
// (like the rest of the SPA's counts), and an irregular plural is passed in.

/** `n` and the noun for it — `one` for exactly 1, else `many` (default: `one` + "s"). */
export function plural(n: number, one: string, many = `${one}s`): string {
  return `${n.toLocaleString('en-US')} ${n === 1 ? one : many}`
}
