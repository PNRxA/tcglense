<script setup lang="ts">
import { computed, ref, toRef } from 'vue'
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
const isPublic = computed(() => visibility.data.value?.public ?? false)
const handle = computed(() => auth.user?.handle ?? visibility.data.value?.handle ?? null)
// The suffix under `/u/{handle}/{game}` — the binder in the current order, from page 1.
const sharePath = computed(() => binderSharePath(props.sort))

const copied = ref<'idle' | 'copied' | 'failed'>('idle')

async function onOpen(open: boolean) {
  if (!open) {
    copied.value = 'idle'
    return
  }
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
      <p v-if="copied === 'copied'" class="text-success text-sm font-medium" role="status">
        Link copied to clipboard.
      </p>
      <p v-else-if="!isPublic" class="text-muted-foreground text-sm">
        Your collection is private, so its binder can't be shared yet. Make it public to get a link
        anyone can open — it shows your whole {{ gameName }} collection, read-only.
      </p>
      <CollectionVisibilityControl
        :game="game"
        :share-path="sharePath"
        link-label="public binder"
      />
    </PopoverContent>
  </Popover>
</template>
