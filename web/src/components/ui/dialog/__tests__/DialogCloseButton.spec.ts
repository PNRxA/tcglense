import { describe, it, expect } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import { Dialog, DialogCloseButton, DialogContent, DialogTitle } from '@/components/ui/dialog'

// Every dialog needs a close control a touch user can see — a near-full-screen panel on a
// phone leaves almost no overlay to tap, and there's no Escape key. This pins the shared X:
// it is a real button named "Close" and clicking it closes the dialog.

function mountDialog(extra?: string) {
  return mount(
    {
      components: { Dialog, DialogCloseButton, DialogContent, DialogTitle },
      props: { extra: { type: String, default: undefined } },
      emits: ['update:open'],
      data: () => ({ open: true }),
      template: `<Dialog :open="open" @update:open="(v) => { open = v; $emit('update:open', v) }">
        <DialogContent><DialogTitle>t</DialogTitle><DialogCloseButton :class="extra" /></DialogContent>
      </Dialog>`,
    },
    { props: { extra }, attachTo: document.body },
  )
}

function closeButton() {
  return [...document.querySelectorAll('button')].find(
    (b) => b.getAttribute('aria-label') === 'Close',
  )
}

describe('DialogCloseButton', () => {
  it('renders a button named "Close", merging a caller class', async () => {
    const wrapper = mountDialog('size-10')
    await flushPromises()
    const button = closeButton()
    expect(button).toBeDefined()
    expect(button!.getAttribute('type')).toBe('button')
    expect(button!.className).toContain('size-10')
    expect(button!.className).toContain('focus-visible:ring-3')
    expect(button!.querySelector('svg')?.getAttribute('aria-hidden')).toBe('true')
    wrapper.unmount()
  })

  it('closes the dialog when clicked', async () => {
    const wrapper = mountDialog()
    await flushPromises()
    closeButton()!.click()
    await flushPromises()
    expect(wrapper.emitted('update:open')).toEqual([[false]])
    expect(document.querySelector('[data-slot="dialog-content"]')).toBeNull()
    wrapper.unmount()
  })
})
