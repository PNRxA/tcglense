import { computed, ref, watch, type Ref } from 'vue'
import { useBinderImportPreviewQuery } from '@/composables/binderQueries'
import { useDebounced } from '@/composables/useDebounced'
import {
  ApiError,
  BINDER_NOT_IN_COLLECTION,
  type BinderImportSpec,
  type ImportBinderRequest,
  type PreviewBinderImportRequest,
} from '@/lib/api'
import {
  defaultImportForm,
  gapsApply,
  importSpec,
  planSummary,
  type BinderImportForm,
} from '@/lib/binderImport'

// The set/product import engine, shared by "Import into this binder" and "New binder → start
// from a set or product": the form, its live dry run, the submit and — for a linked binder
// filling the whole list — the consent step, modelled on `useBinderPlacement`: the request is
// never sent with `add_to_collection` on its own. When the dry run already says copies would be
// added, or the server refuses with `not_in_collection` (the stable code, never a message
// match), the flow parks on `confirm` so the UI can ask "Add N cards to your collection?", and
// only the explicit yes (`confirmAdd`) resends with the flag. `send` is the caller's write (the
// import mutation, or the create mutation with `import`), so both flows share every rule here.
//
// The yes is bound to exactly the import it was asked about: `confirm` snapshots the request
// (and the target it was for) when it is parked, `confirmAdd` sends that snapshot — never the
// form as it stands — and any change to the spec or the target drops it. Likewise `plan` (and
// so `wouldAdd` and the consent's count) is only ever the dry run of the live form: during the
// debounce or while the new key fetches it is null and `previewPending` holds, and neither
// `submit` nor `confirmAdd` sends then.

/** Where the import goes: an existing binder (`binderId`), or a new one with this shape. */
export interface BinderImportTarget {
  binderId?: number
  linked: boolean
  rows: number
  cols: number
  /** No filled and no reserved slot — a new binder always is. */
  empty: boolean
}

/** The collection yes the flow is waiting on; `count` is null when no dry run said how many.
 * `request` is the exact import the yes is for (sent as is, with `add_to_collection`). */
export interface ImportConfirm {
  count: number | null
  request: BinderImportSpec
}

export interface UseBinderImportOptions<T> {
  game: Ref<string>
  target: Ref<BinderImportTarget>
  /** Whether the form is on show — the dry run only runs then. */
  active: Ref<boolean>
  send: (request: ImportBinderRequest) => Promise<T>
}

/** How long the dry run waits for the form to settle (the page-shape steppers). */
const PREVIEW_DEBOUNCE_MS = 250

export function useBinderImport<T>(opts: UseBinderImportOptions<T>) {
  const form = ref<BinderImportForm>(defaultImportForm())
  const ctx = computed(() => ({ linked: opts.target.value.linked, empty: opts.target.value.empty }))
  const spec = computed(() => importSpec(form.value, ctx.value))
  const gaps = computed(() => gapsApply(form.value, ctx.value))

  const liveBody = computed<PreviewBinderImportRequest | null>(() => {
    const s = spec.value
    if (!s || !opts.active.value) return null
    const t = opts.target.value
    return t.binderId != null
      ? { import: s, binder_id: t.binderId }
      : { import: s, linked: t.linked, rows: t.rows, cols: t.cols }
  })
  const body = useDebounced(() => liveBody.value, PREVIEW_DEBOUNCE_MS)
  const preview = useBinderImportPreviewQuery(opts.game, body)

  /** The dry run is still catching up with the form: mid-debounce, or the key is fetching. */
  const previewPending = computed(
    () => liveBody.value != null && (preview.isFetching.value || body.value !== liveBody.value),
  )
  /** The dry run for the form as it stands — null while none is chosen, while it is pending
   * (never the previous form's answer) or when it failed. */
  const plan = computed(() =>
    liveBody.value && !previewPending.value && !preview.error.value
      ? (preview.data.value ?? null)
      : null,
  )
  const previewError = computed(() =>
    liveBody.value && preview.error.value ? preview.error.value.message : '',
  )
  const summary = computed(() =>
    plan.value
      ? planSummary(plan.value, {
          kind: form.value.kind,
          rows: opts.target.value.rows,
          cols: opts.target.value.cols,
        })
      : null,
  )

  const confirm = ref<ImportConfirm | null>(null)
  const error = ref('')
  const pending = ref(false)

  /** What a yes is bound to: the spec plus the target it goes into. */
  function keyOf(s: BinderImportSpec | null): string {
    const t = opts.target.value
    return JSON.stringify([s, t.binderId ?? null, t.linked, t.rows, t.cols])
  }
  const liveKey = computed(() => keyOf(spec.value))
  // Any change to the import or where it goes drops a parked yes — it was for the old one.
  watch(liveKey, () => (confirm.value = null), { flush: 'sync' })

  /** A linked binder taking the whole list, whose dry run says copies would be added. */
  const wouldAdd = computed(
    () => ctx.value.linked && form.value.fill === 'all' && (plan.value?.uncovered ?? 0) > 0,
  )

  async function send(s: BinderImportSpec, addToCollection: boolean): Promise<T | null> {
    if (pending.value) return null
    const key = keyOf(s)
    error.value = ''
    pending.value = true
    try {
      const result = await opts.send(addToCollection ? { ...s, add_to_collection: true } : s)
      confirm.value = null
      return result
    } catch (e) {
      if (
        e instanceof ApiError &&
        e.code === BINDER_NOT_IN_COLLECTION &&
        ctx.value.linked &&
        !addToCollection &&
        // Only park the yes for the import still on show; one changed mid-flight is a plain
        // refusal (the user submits the new one afresh).
        liveKey.value === key
      ) {
        confirm.value = { count: plan.value?.uncovered || null, request: s }
        return null
      }
      confirm.value = null
      error.value = e instanceof ApiError ? e.message : 'Could not import. Please retry.'
      return null
    } finally {
      pending.value = false
    }
  }

  /** Run the import — or, when it would add to the collection, stop for the yes first. Resolves
   * with the caller's answer once done, `null` otherwise (see `confirm` / `error`). */
  function submit(): Promise<T | null> {
    const s = spec.value
    if (!s || previewPending.value) return Promise.resolve(null)
    if (wouldAdd.value) {
      error.value = ''
      confirm.value = { count: plan.value?.uncovered ?? null, request: s }
      return Promise.resolve(null)
    }
    return send(s, false)
  }

  /** The user agreed: import exactly what they said yes to, adding the copies the collection
   * lacks. */
  function confirmAdd(): Promise<T | null> {
    const parked = confirm.value
    if (!parked || previewPending.value) return Promise.resolve(null)
    return send(parked.request, true)
  }

  function cancelConfirm() {
    confirm.value = null
  }

  /** A fresh form (on every open). */
  function reset() {
    form.value = defaultImportForm()
    confirm.value = null
    error.value = ''
  }

  return {
    form,
    spec,
    gaps,
    plan,
    summary,
    previewPending,
    previewError,
    confirm,
    error,
    pending,
    submit,
    confirmAdd,
    cancelConfirm,
    reset,
  }
}

export type BinderImportEngine = ReturnType<typeof useBinderImport>
