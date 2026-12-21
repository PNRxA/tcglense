import { afterEach, describe, expect, it, vi } from 'vitest'
import { ref } from 'vue'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { ApiError } from '@/lib/api'
import DeviceCard from '@/components/devices/DeviceCard.vue'

// The device card every paired-device kind shares: the header, and the rename and unpair
// dialogs over whichever kind's mutations it is given.

let wrapper: VueWrapper
function mountCard() {
  const rename = vi.fn<(vars: unknown) => Promise<unknown>>().mockResolvedValue({})
  const unpair = vi.fn<(id: number) => Promise<unknown>>().mockResolvedValue(undefined)
  wrapper = mount(DeviceCard, {
    attachTo: document.body,
    props: {
      device: { id: 7, name: 'Kitchen', model: 'm5dial', firmware: '0.1.0' },
      noun: 'life counter',
      chip: { label: 'Online', classes: 'bg-success/15 text-success' },
      detail: 'Last seen 5 min ago',
      rename: { mutateAsync: rename, isPending: ref(false) },
      renameNote: 'The name shows on this page.',
      unpair: { mutateAsync: unpair, isPending: ref(false) },
      unpairNote: 'It loses access immediately.',
    },
    slots: { default: '<p>body</p>', actions: '<button>Extra</button>' },
  })
  return { rename, unpair }
}
const dialog = () => document.body.querySelector<HTMLElement>('[role="dialog"]')
async function click(root: ParentNode, label: string) {
  const target = [...root.querySelectorAll('button')].find((b) => b.textContent?.trim() === label)
  target!.click()
  await flushPromises()
}

afterEach(() => wrapper.unmount())

describe('DeviceCard', () => {
  it('shows the device, its chip and the slots', () => {
    mountCard()
    for (const text of [
      'Kitchen',
      'Online',
      'm5dial · firmware 0.1.0 · Last seen',
      'body',
      'Extra',
    ]) {
      expect(wrapper.text()).toContain(text)
    }
  })

  it('renames under the trimmed name', async () => {
    const { rename } = mountCard()
    await click(wrapper.element as HTMLElement, 'Rename')
    expect(dialog()!.textContent).toContain('Rename life counter')
    const input = dialog()!.querySelector('input')!
    input.value = '  Den  '
    input.dispatchEvent(new Event('input'))
    await flushPromises()
    dialog()!.querySelector('form')!.dispatchEvent(new Event('submit'))
    await flushPromises()
    expect(rename).toHaveBeenCalledWith({ id: 7, name: 'Den' })
    expect(dialog()).toBeNull()
  })

  it('unpairs after the warning, and keeps the dialog open on a failure', async () => {
    const { unpair } = mountCard()
    unpair.mockRejectedValueOnce(new ApiError('nope', 500))
    await click(wrapper.element as HTMLElement, 'Unpair')
    expect(dialog()!.textContent).toContain('It loses access immediately.')
    await click(dialog()!, 'Unpair')
    expect(dialog()!.textContent).toContain('nope')
    await click(dialog()!, 'Unpair')
    expect(unpair).toHaveBeenLastCalledWith(7)
    expect(dialog()).toBeNull()
  })
})
