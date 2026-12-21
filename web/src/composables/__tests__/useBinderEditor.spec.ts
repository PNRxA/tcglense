import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { computed, defineComponent, h, nextTick, ref } from 'vue'
import { mount } from '@vue/test-utils'
import { useBinderEditor } from '@/composables/useBinderEditor'

// Move mode: the menu's "Move…" toggles, a drag never does (re-dragging the card already
// picked up keeps move mode on), and the end of a drag — landed or cancelled — leaves no
// stale move mode behind. In the remembered insert mode a page-to-page landing is an `arrange`
// move of the one pocket; a cover pocket at either end still swaps through the plain move.

const mocks = vi.hoisted(() => ({
  move: vi.fn<(vars: unknown) => Promise<unknown>>(),
  arrange: vi.fn<(vars: unknown) => Promise<unknown>>(),
}))

vi.mock('vue-router', () => ({ useRouter: () => ({ push: vi.fn<(to: string) => void>() }) }))
vi.mock('@/composables/binderQueries', async () => {
  const { ref } = await import('vue')
  const mutation = (fn = vi.fn<(vars: unknown) => Promise<unknown>>()) => ({
    mutateAsync: fn,
    isPending: ref(false),
  })
  return {
    useMoveBinderCardMutation: () => mutation(mocks.move),
    useArrangeBinderMutation: () => mutation(mocks.arrange),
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

beforeEach(() => {
  localStorage.clear()
  setActivePinia(createPinia())
  mocks.move.mockReset()
  mocks.arrange.mockReset()
})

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

describe('useBinderEditor insert mode', () => {
  it('lands a page card by inserting it, and remembers the mode', async () => {
    mocks.arrange.mockResolvedValue({})
    const editor = setup()
    editor.moveMode.value = 'insert'
    // The setter reaches the store, which persists it (its watch flushes before the next tick).
    await nextTick()
    expect(localStorage.getItem('tcglense_binder_move_mode')).toBe('insert')
    editor.pickUp(9)
    await editor.drop(2)
    expect(mocks.arrange).toHaveBeenCalledWith({
      game: 'mtg',
      binderId: 4,
      body: { op: 'move', positions: [9], to: 2 },
    })
    expect(mocks.move).not.toHaveBeenCalled()
  })

  it('swaps whenever the cover is at either end', async () => {
    mocks.move.mockResolvedValue({})
    const editor = setup()
    editor.moveMode.value = 'insert'
    editor.pickUp(-1)
    await editor.drop(3)
    editor.pickUp(3)
    await editor.drop(-2)
    expect(mocks.arrange).not.toHaveBeenCalled()
    expect(mocks.move).toHaveBeenCalledTimes(2)
  })

  it("shows the server's message when the insert is refused", async () => {
    const { ApiError } = await import('@/lib/api')
    mocks.arrange.mockRejectedValue(new ApiError('That would run past the last slot.', 422))
    const editor = setup()
    editor.moveMode.value = 'insert'
    editor.pickUp(1)
    await editor.drop(5)
    expect(editor.slotError.value).toBe('That would run past the last slot.')
  })
})
