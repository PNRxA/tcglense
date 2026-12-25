<script setup lang="ts">
import { computed, ref } from 'vue'
import { RouterLink } from 'vue-router'
import { Copy, Globe, Lock } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import SetUsernameDialog from '@/components/collection/SetUsernameDialog.vue'
import { useUpdateBinderMutation } from '@/composables/binderQueries'
import { ApiError, type BinderDetail } from '@/lib/api'
import { siteOrigin } from '@/lib/siteUrl'
import { useAuthStore } from '@/stores/auth'

// The binder's "Share" popover — the deck page's pattern: make public / private, and while
// public, the link with a copy button and a way to the public page. Sharing needs a username
// first; with none (or on the server's 409 that says so) the username dialog opens and a save
// finishes the share it interrupted.
const props = defineProps<{ game: string; binder: BinderDetail }>()

const auth = useAuthStore()
const update = useUpdateBinderMutation()
const error = ref('')
const usernameOpen = ref(false)

const publicPath = computed(() =>
  props.binder.handle ? `/u/${props.binder.handle}/binders/${props.binder.id}` : '',
)
const shareUrl = computed(() => (publicPath.value ? `${siteOrigin()}${publicPath.value}` : ''))

async function setPublic(next: boolean) {
  error.value = ''
  try {
    await update.mutateAsync({
      game: props.game,
      binderId: props.binder.id,
      body: { is_public: next },
    })
  } catch (e) {
    if (e instanceof ApiError && e.status === 409) {
      usernameOpen.value = true
      return
    }
    error.value = 'Could not update sharing. Please retry.'
  }
}

function toggle() {
  if (props.binder.is_public) return void setPublic(false)
  if (!auth.user?.username) {
    usernameOpen.value = true
    return
  }
  void setPublic(true)
}

const copied = ref(false)
function copy() {
  if (!shareUrl.value) return
  void navigator.clipboard.writeText(shareUrl.value).then(() => {
    copied.value = true
    setTimeout(() => (copied.value = false), 2000)
  })
}
</script>

<template>
  <Popover>
    <PopoverTrigger as-child>
      <Button variant="outline" size="sm">
        <component :is="binder.is_public ? Globe : Lock" class="size-4" />
        {{ binder.is_public ? 'Public' : 'Share' }}
      </Button>
    </PopoverTrigger>
    <PopoverContent align="end" class="w-72 p-3">
      <p class="text-sm font-medium">Public sharing</p>
      <p class="text-muted-foreground mt-1 text-xs">
        A public binder is viewable by anyone with the link — its pages and prices, never your
        collection.
      </p>
      <Button
        class="mt-3 w-full"
        size="sm"
        :variant="binder.is_public ? 'outline' : 'default'"
        :disabled="update.isPending.value"
        @click="toggle"
      >
        {{ binder.is_public ? 'Make private' : 'Make public' }}
      </Button>
      <p v-if="error" class="text-destructive mt-2 text-xs">{{ error }}</p>
      <div v-if="binder.is_public && shareUrl" class="mt-3">
        <div class="flex items-center gap-1.5">
          <input
            :value="shareUrl"
            readonly
            aria-label="Public link"
            class="border-input bg-muted min-w-0 flex-1 truncate rounded-md border px-2 py-1 text-xs"
          />
          <Button variant="outline" size="icon" aria-label="Copy link" @click="copy">
            <Copy class="size-4" />
          </Button>
        </div>
        <p v-if="copied" class="text-muted-foreground mt-1 text-xs">Copied!</p>
        <RouterLink :to="publicPath" class="text-primary mt-2 inline-block text-xs underline"
          >View public page</RouterLink
        >
      </div>
    </PopoverContent>
  </Popover>
  <SetUsernameDialog v-model:open="usernameOpen" @saved="setPublic(true)" />
</template>
