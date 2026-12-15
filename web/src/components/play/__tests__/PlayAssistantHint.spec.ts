import { describe, expect, it, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import PlayAssistantHint from '../PlayAssistantHint.vue'

// The lobby's assistant hint: generic for an ordinary room, the exact sentence to give the
// assistant for a room opened from a finished draft — and nothing at all without MCP.

const mcp = vi.hoisted(() => ({ enabled: true }))
vi.mock('@/composables/usePublicConfig', async () => {
  const { computed } = await import('vue')
  return { useMcpEnabled: () => computed(() => mcp.enabled) }
})

function mountHint(props: Record<string, unknown>) {
  return mount(PlayAssistantHint, {
    props: { code: 'ABC234', ...props },
    global: { stubs: { RouterLink: { template: '<a><slot /></a>' } } },
  })
}

describe('PlayAssistantHint', () => {
  it('names the room for an ordinary room', () => {
    mcp.enabled = true
    const wrapper = mountHint({})
    expect(wrapper.text()).toContain('ask it to join room')
    expect(wrapper.find('[data-testid="play-assistant-sentence"]').exists()).toBe(false)
  })

  it("names the room, the bot and the draft for a draft's room", () => {
    mcp.enabled = true
    const wrapper = mountHint({ draft: { draftId: 12, botSeat: 2 } })
    expect(wrapper.get('[data-testid="play-assistant-sentence"]').text()).toContain(
      "Join my play room ABC234 and load Bot 2's deck from draft 12.",
    )
  })

  it('renders nothing where the deployment has no MCP', () => {
    mcp.enabled = false
    const wrapper = mountHint({ draft: { draftId: 12, botSeat: 2 } })
    expect(wrapper.text()).toBe('')
  })
})
