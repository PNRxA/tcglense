import { describe, it, expect, beforeEach, vi } from 'vitest'
import { ref } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import type { AlertChannels } from '@/lib/api'
import { ApiError } from '@/lib/api'

// The channels query and the save mutation are mocked (like SetPriceAlert.spec.ts) so the card
// mounts without the authed wiring — these tests are about what it renders from the saved
// settings, its inline validation, the body it sends and the no-channel warning.
const mocks = vi.hoisted(() => ({
  data: null as unknown as import('vue').Ref<AlertChannels | undefined>,
  mutateAsync: vi.fn<(body: unknown) => Promise<unknown>>(),
  // This card's own save in flight, and any alert-channels save (either card) in flight.
  pending: null as unknown as import('vue').Ref<boolean>,
  saving: null as unknown as import('vue').Ref<boolean>,
}))
vi.mock('@/composables/useAlerts', () => ({
  useAlertChannelsQuery: () => ({ data: mocks.data, isPending: ref(false) }),
  useSetAlertChannelsMutation: () => ({ mutateAsync: mocks.mutateAsync, isPending: mocks.pending }),
  useAlertChannelsSaving: () => mocks.saving,
}))

import BigMoveAlertsCard from '../BigMoveAlertsCard.vue'

// The reka select chrome renders inline so the card mounts in jsdom; the selects' values are
// driven through the form's state in the payload test instead of a click on a teleported list.
const PassThrough = { template: '<div><slot /></div>' }
const stubs = {
  Select: PassThrough,
  SelectTrigger: PassThrough,
  SelectContent: PassThrough,
  SelectItem: PassThrough,
  SelectValue: PassThrough,
}

function channels(over: Partial<AlertChannels> = {}): AlertChannels {
  return {
    discord_webhook_url: 'https://discord.com/api/webhooks/1/a',
    discord_enabled: true,
    telegram_bot_token: null,
    telegram_chat_id: null,
    telegram_enabled: true,
    email_enabled: false,
    email_available: false,
    sld_release_enabled: true,
    set_release_enabled: false,
    collection_move_enabled: false,
    collection_move_percent: 25,
    collection_move_window_days: 7,
    collection_move_min_price: '1.00',
    collection_move_direction: 'up',
    ...over,
  }
}

async function mountCard(data: AlertChannels) {
  mocks.data = ref(data)
  const wrapper = mount(BigMoveAlertsCard, { global: { stubs } })
  await flushPromises()
  return wrapper
}

const percentInput = (w: Awaited<ReturnType<typeof mountCard>>) => w.find('#big-move-percent')
const minPriceInput = (w: Awaited<ReturnType<typeof mountCard>>) => w.find('#big-move-min-price')

beforeEach(() => {
  mocks.mutateAsync.mockReset()
  mocks.pending = ref(false)
  mocks.saving = ref(false)
})

describe('BigMoveAlertsCard', () => {
  it('renders off by default with the fields hidden', async () => {
    const wrapper = await mountCard(channels())
    expect(wrapper.text()).toContain('Big moves in your collection')
    expect(wrapper.get('#big-move-enabled').attributes('aria-checked')).toBe('false')
    expect(percentInput(wrapper).exists()).toBe(false)
    // The fine print is there either way.
    expect(wrapper.text()).toContain('at most once per window')
    expect(wrapper.text()).toContain('not your wish list or sealed products')
  })

  it('prefills the fields from the saved settings when on', async () => {
    const wrapper = await mountCard(
      channels({
        collection_move_enabled: true,
        collection_move_percent: 40,
        collection_move_min_price: '2.50',
      }),
    )
    expect((percentInput(wrapper).element as HTMLInputElement).value).toBe('40')
    expect((minPriceInput(wrapper).element as HTMLInputElement).value).toBe('2.50')
  })

  it('shows inline errors at the bounds and does not submit', async () => {
    const wrapper = await mountCard(channels({ collection_move_enabled: true }))
    await percentInput(wrapper).setValue('4')
    expect(wrapper.text()).toContain('Enter a whole number from 5 to 1000.')
    expect(percentInput(wrapper).attributes('aria-invalid')).toBe('true')
    await percentInput(wrapper).setValue('1001')
    expect(wrapper.text()).toContain('Enter a whole number from 5 to 1000.')
    await minPriceInput(wrapper).setValue('1.234')
    expect(wrapper.text()).toContain('Enter a dollar amount')
    await wrapper.get('form').trigger('submit')
    await flushPromises()
    expect(mocks.mutateAsync).not.toHaveBeenCalled()
  })

  it('sends the saved channels plus the big-move settings', async () => {
    // Like the real mutation: the server normalises the floor and the cache takes the answer.
    mocks.mutateAsync.mockImplementation(async (body) => {
      const result = { ...channels(), ...(body as Partial<AlertChannels>) }
      result.collection_move_min_price = '2.00'
      mocks.data.value = result
      return result
    })
    const wrapper = await mountCard(channels())
    await wrapper.get('#big-move-enabled').trigger('click')
    await percentInput(wrapper).setValue('30')
    await minPriceInput(wrapper).setValue('2')
    await wrapper.get('form').trigger('submit')
    await flushPromises()
    expect(mocks.mutateAsync).toHaveBeenCalledWith({
      discord_webhook_url: 'https://discord.com/api/webhooks/1/a',
      discord_enabled: true,
      telegram_bot_token: null,
      telegram_chat_id: null,
      telegram_enabled: true,
      email_enabled: false,
      sld_release_enabled: true,
      set_release_enabled: false,
      collection_move_enabled: true,
      collection_move_percent: 30,
      collection_move_window_days: 7,
      collection_move_min_price: '2',
      collection_move_direction: 'up',
    })
    expect(wrapper.text()).toContain('Big-move alerts saved.')
    expect((minPriceInput(wrapper).element as HTMLInputElement).value).toBe('2.00')
  })

  it('surfaces a server 422 gracefully', async () => {
    mocks.mutateAsync.mockRejectedValue(
      new ApiError('collection_move_percent must be between 5 and 1000', 422),
    )
    const wrapper = await mountCard(channels({ collection_move_enabled: true }))
    await wrapper.get('form').trigger('submit')
    await flushPromises()
    const alert = wrapper.get('[role="alert"]')
    expect(alert.text()).toContain("Those settings weren't accepted")
  })

  it('warns next to the switch when no channel would deliver', async () => {
    const wrapper = await mountCard(
      channels({ discord_webhook_url: null, collection_move_enabled: true }),
    )
    expect(wrapper.get('#big-move-channel-warning').text()).toContain('No delivery channel')
    expect(wrapper.get('#big-move-enabled').attributes('aria-describedby')).toBe(
      'big-move-channel-warning',
    )
  })

  it('does not warn when a channel is on, or while big moves are off', async () => {
    const on = await mountCard(channels({ collection_move_enabled: true }))
    expect(on.find('#big-move-channel-warning').exists()).toBe(false)
    const off = await mountCard(channels({ discord_webhook_url: null }))
    expect(off.find('#big-move-channel-warning').exists()).toBe(false)
  })

  it('warns when the only saved channel is switched off', async () => {
    const wrapper = await mountCard(
      channels({ discord_enabled: false, collection_move_enabled: true }),
    )
    expect(wrapper.find('#big-move-channel-warning').exists()).toBe(true)
  })

  it('refuses a drop threshold of 100% or more inline', async () => {
    const wrapper = await mountCard(
      channels({ collection_move_enabled: true, collection_move_direction: 'down' }),
    )
    expect(wrapper.text()).toContain('5–99%.')
    await percentInput(wrapper).setValue('100')
    expect(wrapper.text()).toContain("A drop can't reach 100%")
    await wrapper.get('form').trigger('submit')
    await flushPromises()
    expect(mocks.mutateAsync).not.toHaveBeenCalled()
  })

  it('cannot save while any alert-channels save is in flight', async () => {
    mocks.saving.value = true
    const wrapper = await mountCard(channels({ collection_move_enabled: true }))
    expect(wrapper.get('button[type="submit"]').attributes('disabled')).toBeDefined()
    await wrapper.get('form').trigger('submit')
    await flushPromises()
    expect(mocks.mutateAsync).not.toHaveBeenCalled()
  })

  it('locks its fields while its own save is in flight', async () => {
    const wrapper = await mountCard(channels({ collection_move_enabled: true }))
    expect(wrapper.get('fieldset').attributes('disabled')).toBeUndefined()
    mocks.pending.value = true
    await flushPromises()
    expect(wrapper.get('fieldset').attributes('disabled')).toBeDefined()
  })
})
