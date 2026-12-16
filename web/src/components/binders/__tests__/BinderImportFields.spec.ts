import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import { defaultImportForm } from '@/lib/binderImport'
import BinderImportFields from '../BinderImportFields.vue'

// The shared import fields: the fill choice only on a linked binder, the gaps box enabled only
// where gaps can exist (with the reason otherwise, shown unticked), the start choice only for a
// binder in use, and the dry run's plan line with its refusal reason.

function render(props: Record<string, unknown> = {}) {
  return mount(BinderImportFields, {
    props: {
      game: 'mtg',
      linked: true,
      gaps: true,
      summary: null,
      form: defaultImportForm(),
      ...props,
    },
    global: { stubs: { BinderImportSourcePicker: true } },
  })
}

describe('BinderImportFields', () => {
  it('offers the fill choice and an enabled gaps box on a linked binder', () => {
    const wrapper = render()
    expect(wrapper.text()).toContain('Cards I own')
    expect(wrapper.text()).toContain('The whole set')
    const box = wrapper.get('input[type="checkbox"]')
    expect(box.attributes('disabled')).toBeUndefined()
    expect((box.element as HTMLInputElement).checked).toBe(true)
    expect(wrapper.text()).not.toContain('Where to start')
  })

  it('disables gaps with a reason on a standalone binder', () => {
    const wrapper = render({ linked: false, gaps: false })
    expect(wrapper.text()).not.toContain('Cards I own')
    const box = wrapper.get('input[type="checkbox"]')
    expect(box.attributes('disabled')).toBeDefined()
    expect((box.element as HTMLInputElement).checked).toBe(false)
    expect(wrapper.text()).toContain('takes every card')
  })

  it('says "guaranteed cards" for a product and picks the whole list', async () => {
    const wrapper = render({ form: { ...defaultImportForm(), kind: 'product' } })
    const whole = wrapper.findAll('[role="radio"]').find((r) => r.text().includes('guaranteed'))!
    await whole.trigger('click')
    const updates = wrapper.emitted('update:form')!
    const emitted = updates[updates.length - 1]![0] as { fill: string }
    expect(emitted.fill).toBe('all')
  })

  it('offers where to start, and shows the plan and why it would be refused', () => {
    const wrapper = render({
      showStart: true,
      summary: { parts: ['81 cards', '81 placed'], tone: 'error', problem: "Doesn't fit." },
    })
    expect(wrapper.text()).toContain('Start on a new page')
    expect(wrapper.get('[data-testid="binder-import-plan"]').text()).toBe('81 cards · 81 placed')
    expect(wrapper.text()).toContain("Doesn't fit.")
  })
})
