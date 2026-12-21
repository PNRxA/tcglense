import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ref } from 'vue'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import type { BuyList, BuyListCard } from '@/lib/api'
import BuyListDialog from '../BuyListDialog.vue'

// The shared buy dialog's standalone "Copy list": shown beside the count line for any list
// with rows (any game, stores or none), it copies the whole list in the card `.txt` export's
// line grammar and says so; an empty list has no button.

const data = ref<BuyList | undefined>(undefined)
vi.mock('@/lib/queries', () => ({
  useAuthedQuery: () => ({
    data,
    isPending: ref(false),
    isFetching: ref(false),
    isError: ref(false),
    error: ref(null),
  }),
}))
vi.mock('@/composables/useCurrency', () => ({ useCurrency: () => ({ currency: ref('USD') }) }))

function card(overrides: Partial<BuyListCard> = {}): BuyListCard {
  return {
    card_id: 'sf-1',
    name: 'Sol Ring',
    set_code: 'cmm',
    collector_number: '410',
    quantity: 2,
    foil_quantity: 1,
    tcgplayer_id: 500123,
    ...overrides,
  }
}

function buyList(cards: BuyListCard[]): BuyList {
  return { cards, products: [], total_cards: cards.length, total_products: 0, truncated: false }
}

const source = { key: ['test-buy-list'], load: async () => buyList([]) }
const writeText = vi.fn<(text: string) => Promise<void>>()
let wrapper: VueWrapper | undefined

beforeEach(() => {
  writeText.mockReset().mockResolvedValue(undefined)
  Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true })
})
afterEach(() => {
  wrapper?.unmount()
  wrapper = undefined
  data.value = undefined
  document.body.innerHTML = ''
})

async function openDialog(game = 'mtg') {
  wrapper = mount(BuyListDialog, { props: { game, source }, attachTo: document.body })
  await wrapper.find('button').trigger('click')
  await flushPromises()
}
const copyButton = () =>
  document.body.querySelector<HTMLButtonElement>('[data-testid="buy-list-copy"]')

describe('BuyListDialog — Copy list', () => {
  it('copies the whole list as text lines and shows the copied state', async () => {
    data.value = buyList([card(), card({ name: 'Arcane Signet', set_code: 'eld', quantity: 0 })])
    await openDialog()
    const button = copyButton()
    expect(button?.textContent).toContain('Copy list')
    button!.click()
    await flushPromises()
    expect(writeText).toHaveBeenCalledWith(
      '2 Sol Ring (CMM) 410\n1 Sol Ring (CMM) 410 *F*\n1 Arcane Signet (ELD) 410 *F*',
    )
    expect(copyButton()?.textContent).toContain('Copied')
    expect(document.body.textContent).toContain('List copied to the clipboard.')
  })

  it('is offered for a game with no stores registered', async () => {
    data.value = buyList([card()])
    await openDialog('pokemon')
    expect(copyButton()).not.toBeNull()
    expect(document.body.textContent).not.toContain('Open TCGplayer')
  })

  it('shows the list to copy by hand when the clipboard is denied', async () => {
    writeText.mockRejectedValue(new Error('denied'))
    data.value = buyList([card({ foil_quantity: 0 })])
    await openDialog()
    copyButton()!.click()
    await flushPromises()
    const text = document.body.querySelector<HTMLTextAreaElement>(
      '[data-testid="buy-list-copy-text"]',
    )
    expect(text?.value).toBe('2 Sol Ring (CMM) 410')
    expect(copyButton()?.textContent).toContain('Copy list')
  })

  it('has no copy button for an empty list', async () => {
    data.value = buyList([])
    await openDialog()
    expect(copyButton()).toBeNull()
    expect(document.body.textContent).toContain('Nothing to buy')
  })
})
