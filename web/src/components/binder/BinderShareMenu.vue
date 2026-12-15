<script setup lang="ts">
import { computed, ref, toRef, watch } from 'vue'
import { Share2 } from '@lucide/vue'
import CollectionVisibilityControl from '@/components/collection/CollectionVisibilityControl.vue'
import { Button } from '@/components/ui/button'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { useGameName } from '@/composables/useCatalog'
import { useCollectionVisibilityQuery } from '@/composables/useCollectionVisibility'
import { binderSharePath, type BinderSort } from '@/lib/binder'
import { useAuthStore } from '@/stores/auth'

// The owner's binder Share menu. The share link is the public binder URL — there is no share
// token: it works exactly while this game's collection is public (the per-game visibility flag
// the collection landing's settings menu toggles), and a private collection's link answers the
// same "not found" as an unknown one. So the menu is the existing visibility control pointed at
// the binder page: when the collection is public, opening the menu copies the link (keeping the
// current order) at once; when it is private, it explains why there is nothing to share yet and
// offers the same switch.
const props = defineProps<{ game: string; sort: BinderSort }>()
const game = toRef(props, 'game')
const gameName = useGameName(game)

const auth = useAuthStore()
const visibility = useCollectionVisibilityQuery(game)
// Resolved = the visibility is known. Until then (loading, or a failed first load) the menu
// claims neither "public" nor "private" — a public collection's owner must never be told it
// is private while the query is in flight.
const resolved = computed(() => visibility.data.value !== undefined)
const isPublic = computed(() => visibility.data.value?.public ?? false)
const handle = computed(() => auth.user?.handle ?? visibility.data.value?.handle ?? null)
// The suffix under `/u/{handle}/{game}` — the binder in the current order, from page 1.
const sharePath = computed(() => binderSharePath(props.sort))

const copied = ref<'idle' | 'copied' | 'failed'>('idle')
const open = ref(false)
// Opened before the visibility resolved: the open-time copy runs once it does (if public).
const copyWhenResolved = ref(false)

async function copyLink() {
  if (!isPublic.value || !handle.value) return
  try {
    await navigator.clipboard.writeText(
      `${window.location.origin}/u/${handle.value}/${game.value}${sharePath.value}`,
    )
    copied.value = 'copied'
  } catch {
    copied.value = 'failed'
  }
}

async function onOpen(next: boolean) {
  open.value = next
  if (!next) {
    copied.value = 'idle'
    copyWhenResolved.value = false
    return
  }
  if (!resolved.value) {
    copyWhenResolved.value = true
    return
  }
  await copyLink()
}

// The data landed while the menu is open: run the open-time copy once, now. Keyed on the
// first resolution only — a later switch to public inside the menu doesn't copy by itself.
watch(resolved, (now) => {
  if (!now || !copyWhenResolved.value) return
  copyWhenResolved.value = false
  if (open.value) void copyLink()
})
</script>

<template>
  <Popover @update:open="onOpen">
    <PopoverTrigger as-child>
      <Button variant="outline" size="sm">
        <Share2 />
        Share
      </Button>
    </PopoverTrigger>
    <PopoverContent align="end" class="w-80 space-y-3">
      <h3 class="text-muted-foreground text-xs font-medium tracking-wide uppercase">
        Share this binder
      </h3>
      <p v-if="!resolved && visibility.isError.value" class="text-destructive text-sm">
        Couldn't load your sharing settings. Close this menu and try again.
      </p>
      <p v-else-if="!resolved" class="text-muted-foreground text-sm" role="status">
        Checking your sharing settings…
      </p>
      <template v-else>
        <p v-if="copied === 'copied'" class="text-success text-sm font-medium" role="status">
          Link copied to clipboard.
        </p>
        <p v-else-if="copied === 'failed'" class="text-warning text-sm" role="status">
          Couldn't copy the link automatically — copy it from the field below.
        </p>
        <p v-else-if="!isPublic" class="text-muted-foreground text-sm">
          Your collection is private, so its binder can't be shared yet. Make it public to get a
          link anyone can open — it shows your whole {{ gameName }} collection, read-only.
        </p>
        <CollectionVisibilityControl
          :game="game"
          :share-path="sharePath"
          link-label="public binder"
        />
      </template>
    </PopoverContent>
  </Popover>
</template>
