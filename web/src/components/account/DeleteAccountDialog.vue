<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import { LoaderCircle } from '@lucide/vue'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'
import { Button, buttonVariants } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { useDeleteAccountMutation } from '@/composables/useDeleteAccount'
import { ApiError } from '@/lib/api'
import { useAuthStore } from '@/stores/auth'

const open = defineModel<boolean>('open', { default: false })

const auth = useAuthStore()
const router = useRouter()
const deletion = useDeleteAccountMutation()
const password = ref('')
const error = ref<string | null>(null)
// Held separately so the address stays put while the dialog closes after the sign-out.
const email = ref('')

const busy = computed(() => deletion.isPending.value)
const canDelete = computed(() => password.value.length > 0 && !busy.value)

// The typed password never outlives the dialog, whichever way it closes.
watch(
  open,
  (isOpen) => {
    password.value = ''
    error.value = null
    if (isOpen) email.value = auth.user?.email ?? ''
  },
  { immediate: true },
)

// Once the request is on its way it can't be called back, so don't let the dialog look as if
// closing it would.
function setOpen(value: boolean) {
  if (!busy.value) open.value = value
}

async function confirmDelete() {
  if (!canDelete.value) return
  error.value = null
  try {
    await deletion.mutateAsync({ password: password.value })
  } catch (err) {
    password.value = ''
    error.value =
      err instanceof ApiError && err.status === 403
        ? 'That password is incorrect.'
        : err instanceof ApiError
          ? err.message
          : 'Could not delete your account. Please try again.'
    return
  }
  open.value = false
  await router.push('/')
}
</script>

<template>
  <Dialog :open="open" @update:open="setOpen">
    <DialogContent
      class="bg-background max-h-[85dvh] w-[min(92vw,28rem)] overflow-y-auto rounded-xl border p-6 shadow-xl"
    >
      <DialogTitle class="text-lg font-semibold">Delete your account?</DialogTitle>
      <DialogDescription class="text-muted-foreground mt-2 text-sm">
        This permanently deletes
        <span class="text-foreground font-medium break-all">{{ email }}</span
        >. It happens at once, and nobody can restore it.
      </DialogDescription>
      <ul class="text-muted-foreground mt-3 list-disc space-y-1 pl-5 text-sm">
        <li>Your collection, wish list, decks and binders, and any public pages for them</li>
        <li>Your life-counter games, leagues, price alerts, and the play tables you host</li>
        <li>Every sign-in, API key, connected app and paired device stops working</li>
      </ul>
      <p class="text-muted-foreground mt-3 text-sm">
        Want to keep a copy? Export your collection and decks first.
      </p>

      <form class="mt-4" @submit.prevent="confirmDelete">
        <!-- For password managers: which account the password below belongs to. -->
        <input type="text" name="username" autocomplete="username" :value="email" hidden readonly />
        <Label for="delete-account-password">Enter your password to confirm</Label>
        <Input
          id="delete-account-password"
          v-model="password"
          class="mt-2"
          type="password"
          autocomplete="current-password"
          :disabled="busy"
          :aria-invalid="error ? true : undefined"
          :aria-describedby="error ? 'delete-account-error' : undefined"
        />
        <p
          v-if="error"
          id="delete-account-error"
          class="text-destructive mt-2 text-sm"
          role="alert"
        >
          {{ error }}
        </p>
        <div class="mt-5 flex justify-end gap-2">
          <DialogClose
            :class="buttonVariants({ variant: 'outline' })"
            type="button"
            :disabled="busy"
          >
            Cancel
          </DialogClose>
          <Button variant="destructive" type="submit" :disabled="!canDelete">
            <LoaderCircle v-if="busy" class="size-4 animate-spin" />
            Delete my account
          </Button>
        </div>
      </form>
    </DialogContent>
  </Dialog>
</template>
