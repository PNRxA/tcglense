import { describe, expect, it, vi } from 'vitest'
import { computed, defineComponent, h, ref } from 'vue'
import { mount } from '@vue/test-utils'
import { useBinderEditor } from '@/composables/useBinderEditor'

// Move mode: the menu's "Move…" toggles, a drag never does (re-dragging the card already
// picked up keeps move mode on), and the end of a drag — landed or cancelled — leaves no
// stale move mode behind.

const mocks = vi.hoisted(() => ({ move: vi.fn<(vars: unknown) => Promise<unknown>>() }))

vi.mock('vue-router', () => ({ useRouter: () => ({ push: vi.fn<(to: string) => void>() }) }))
vi.mock('@/composables/binderQueries', async () => {
  const { ref } = await import('vue')
  const mutation = (fn = vi.fn<(vars: unknown) => Promise<unknown>>()) => ({
    mutateAsync: fn,
    isPending: ref(false),
  })
  return {
    useMoveBinderCardMutation: () => mutation(mocks.move),
    useRemoveBinderCardMutation: () => mutation(),
    useUpdateBinderMutation: () => mutation(),
    useDeleteBinderMutation: () => mutation(),
  }
})

function setup() {
  let editor!: ReturnType<typeof useBinderEditor>
  mount(
    defineComponent({
      setup() {
        editor = useBinderEditor(
          computed(() => 'mtg'),
          // Only `id` is read by a move.
          ref({ id: 4 } as never),
        )
        return () => h('div')
      },
    }),
  )
  return editor
}

describe('useBinderEditor move mode', () => {
  it('toggles from the menu but never from a drag', () => {
    const editor = setup()
    editor.pickUp(2)
    expect(editor.moving.value).toBe(2)
    // A drag of the card already picked up keeps it picked up.
    editor.startDrag(2)
    expect(editor.moving.value).toBe(2)
    editor.startDrag(2)
    expect(editor.moving.value).toBe(2)
    // The menu's "Move…" again puts it down.
    editor.pickUp(2)
    expect(editor.moving.value).toBeNull()
  })

  it('a cancelled drag ends move mode, so the next drag works', () => {
    const editor = setup()
    editor.startDrag(5)
    editor.endDrag()
    expect(editor.moving.value).toBeNull()
    editor.startDrag(5)
    expect(editor.moving.value).toBe(5)
  })

  it('a landed drag moves the card once and ends move mode', async () => {
    mocks.move.mockResolvedValue({})
    const editor = setup()
    editor.startDrag(1)
    const landed = editor.drop(7)
    editor.endDrag()
    await landed
    expect(mocks.move).toHaveBeenCalledTimes(1)
    expect(mocks.move).toHaveBeenCalledWith({ game: 'mtg', binderId: 4, from: 1, to: 7 })
    expect(editor.moving.value).toBeNull()
  })
})
