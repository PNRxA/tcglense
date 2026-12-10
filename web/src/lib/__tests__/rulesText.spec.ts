import { describe, expect, it } from 'vitest'
import { splitRuleRefs } from '@/lib/rulesText'

/** The linked numbers only, in order. */
function links(text: string): string[] {
  return splitRuleRefs(text).flatMap((segment) => (segment.number ? [segment.number] : []))
}

describe('splitRuleRefs', () => {
  it('round-trips the text exactly', () => {
    const text = 'See rules 601.2b and 601.2f–h. (See rule 510, “Combat Damage Step.”)'
    expect(
      splitRuleRefs(text)
        .map((segment) => segment.text)
        .join(''),
    ).toBe(text)
  })

  it('returns plain text untouched', () => {
    expect(splitRuleRefs('Each player starts with 20 life.')).toEqual([
      { text: 'Each player starts with 20 life.' },
    ])
    expect(splitRuleRefs('')).toEqual([])
  })

  it('links a rule, subrule and lettered subrule after "rule"', () => {
    expect(splitRuleRefs('See rule 702.19b.')).toEqual([
      { text: 'See rule ' },
      { text: '702.19b', number: '702.19b' },
      { text: '.' },
    ])
    expect(links('See rule 613, “Interaction of Continuous Effects.”')).toEqual(['613'])
    expect(links('as described in rule 704.5aa')).toEqual(['704.5aa'])
    expect(links('Rules 301.5a–f apply')).toEqual(['301.5a'])
  })

  it('leaves a sentence-ending period off the number', () => {
    expect(links('See rule 704.')).toEqual(['704'])
    expect(links('See rule 111.10.')).toEqual(['111.10'])
  })

  it('links the start of a range and keeps its tail plain', () => {
    expect(splitRuleRefs('rules 601.2f–h.')).toEqual([
      { text: 'rules ' },
      { text: '601.2f', number: '601.2f' },
      { text: '–h.' },
    ])
    expect(links('see rules 119.7–8 and 510.1c-d')).toEqual(['119.7', '510.1c'])
  })

  it('follows a list continued by commas, "and" and "or"', () => {
    expect(links('rules 716, 721, and 723 apply')).toEqual(['716', '721', '723'])
    expect(links('see rule 701.50a or 701.50d')).toEqual(['701.50a', '701.50d'])
    expect(links('rules 601.2b and 601.2f–h.')).toEqual(['601.2b', '601.2f'])
    expect(links('rule 110.5 and rule 710')).toEqual(['110.5', '710'])
  })

  it('stops a list at a separator not followed by a number', () => {
    expect(splitRuleRefs('rules 608.3a and b are performed')).toEqual([
      { text: 'rules ' },
      { text: '608.3a', number: '608.3a' },
      { text: ' and b are performed' },
    ])
  })

  it('links a section number after "section"', () => {
    expect(links('See section 4, “Zones.”')).toEqual(['4'])
    expect(links('see section 40')).toEqual([])
    expect(links('see section 4.2')).toEqual([])
  })

  it('never links a number without "rule" or "section" before it', () => {
    expect(links('Perform the actions listed in 103.2a–e in order')).toEqual([])
    expect(links('A player with 0 or less life loses. Draw seven cards.')).toEqual([])
    expect(links('rules of 702.19')).toEqual([])
  })

  it('rejects what is not a rule number', () => {
    expect(links('the rule 20 life')).toEqual([])
    expect(links('rule 1000')).toEqual([])
    expect(links('rule 099')).toEqual([])
    expect(links('rule 702.19bxy')).toEqual([])
    expect(links('rule 702.19B')).toEqual([])
    expect(links('subrules 702.19')).toEqual([])
  })
})
