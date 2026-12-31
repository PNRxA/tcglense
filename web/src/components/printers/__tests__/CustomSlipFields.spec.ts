import { describe, expect, it } from 'vitest'
import { defineComponent, h, ref } from 'vue'
import { mount } from '@vue/test-utils'
import { VueQueryPlugin } from '@tanstack/vue-query'
import CustomSlipFields from '@/components/printers/CustomSlipFields.vue'
import {
  DEFAULT_SLIP_LIMITS,
  emptySlipDraft,
  slipDraftIssues,
  switchSlipMode,
  type SlipDraft,
} from '@/lib/printerSlips'

// The custom token's fields: locked while a print is sent, the name tied to its hint (an error
// only once typed and cleared), and the rules-text counter counting what prints.

function mountFields(opts: { disabled?: boolean; draft?: Partial<SlipDraft> } = {}) {
  const draft = ref<SlipDraft>({ ...emptySlipDraft(), ...opts.draft })
  const Host = defineComponent({
    setup() {
      return () =>
        h(CustomSlipFields, {
          draft: draft.value,
          'onUpdate:draft': (next: SlipDraft) => (draft.value = next),
          mode: draft.value.mode,
          'onUpdate:mode': (next: SlipDraft['mode']) =>
            (draft.value = switchSlipMode(draft.value, next)),
          limits: DEFAULT_SLIP_LIMITS,
          issues: slipDraftIssues(draft.value, DEFAULT_SLIP_LIMITS),
          disabled: opts.disabled,
        })
    },
  })
  return {
    wrapper: mount(Host, { attachTo: document.body, global: { plugins: [VueQueryPlugin] } }),
    draft,
  }
}

describe('CustomSlipFields', () => {
  it('locks every field and the quick start while a print is being sent', () => {
    const { wrapper } = mountFields({ disabled: true })
    const controls = wrapper.findAll('input, textarea, button')
    expect(controls.length).toBeGreaterThanOrEqual(6)
    for (const control of controls) expect(control.element.matches(':disabled')).toBe(true)
    wrapper.unmount()
  })

  it('ties the name to its hint, and marks it only once typed and cleared', async () => {
    const { wrapper } = mountFields()
    const name = wrapper.get('input[placeholder="Beast"]')
    const hintId = name.attributes('aria-describedby')!
    const hint = wrapper.get(`[id="${hintId}"]`)
    expect(hint.text()).toContain('Required')
    expect(name.attributes('aria-invalid')).toBeUndefined()

    await name.setValue('Beast')
    await name.setValue('')
    expect(wrapper.get('input[placeholder="Beast"]').attributes('aria-invalid')).toBe('true')
    expect(wrapper.get(`[id="${hintId}"]`).text()).toBe('Give the token a name.')
    wrapper.unmount()
  })

  it('counts the cleaned rules text and flags it past the limit', async () => {
    const { wrapper } = mountFields({ draft: { name: 'X', text: 'Flying\n\n   \n  Trample  ' } })
    const textarea = wrapper.get('textarea')
    const counter = wrapper.get(`[id="${textarea.attributes('aria-describedby')!.split(' ')[0]}"]`)
    expect(counter.text()).toContain('14 / 500')
    // No hard cap at the limit itself (the browser can't count what the server counts).
    expect(Number(textarea.attributes('maxlength'))).toBeGreaterThan(500)

    await textarea.setValue('a'.repeat(501))
    expect(counter.classes()).toContain('text-destructive')
    expect(textarea.attributes('aria-invalid')).toBe('true')
    expect(wrapper.text()).toContain('at most 500 characters')
    wrapper.unmount()
  })
})
