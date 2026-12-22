<script setup lang="ts">
import { computed } from 'vue'
import { Check, LoaderCircle, Tablet, TriangleAlert } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'
import { Button, buttonVariants } from '@/components/ui/button'
import { Label } from '@/components/ui/label'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import DisplayPreview from '@/components/cardDisplays/DisplayPreview.vue'
import { useSendToDisplay, type DisplayableCard } from '@/composables/useSendToDisplay'

// "Send to display" for one card: the display (a picker only with more than one), the face (only
// when each has its own image), the raster that display would get, then send. The engine is
// `useSendToDisplay`. Opened by SendToDisplayButton, which only exists with a paired display.
const props = defineProps<{ game: string; card: DisplayableCard }>()
const open = defineModel<boolean>('open', { default: false })

const { displays, display, selectedId, faces, face, sent, sendError, sending, canSend, send } =
  useSendToDisplay(
    () => props.game,
    () => props.card,
    open,
  )

const previewTarget = computed(
  () =>
    display.value && {
      display: display.value,
      game: props.game,
      cardId: props.card.id,
      face: Number(face.value),
    },
)
/** The card this one replaces (latest wins), when it is a different one. */
const replaces = computed(() => {
  const current = display.value?.current
  return current && !sent.value && current.card_id !== props.card.id ? current.name : null
})
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent
      class="bg-background max-h-[90vh] w-[min(92vw,26rem)] overflow-y-auto rounded-xl border p-6 shadow-xl"
    >
      <DialogTitle class="flex items-center gap-2 text-lg font-semibold">
        <Tablet class="size-5" /> Send to display
      </DialogTitle>
      <DialogDescription class="text-muted-foreground mt-1 text-sm">
        Show <span class="text-foreground font-medium">{{ card.name }}</span> on your card display.
      </DialogDescription>

      <form class="mt-4 space-y-4" @submit.prevent="send">
        <div class="space-y-1.5">
          <Label>Display</Label>
          <Select v-if="displays.length > 1" v-model="selectedId" :disabled="sending">
            <SelectTrigger aria-label="Display" class="w-full"><SelectValue /></SelectTrigger>
            <SelectContent>
              <SelectItem v-for="d in displays" :key="d.id" :value="String(d.id)">
                {{ d.name }}
              </SelectItem>
            </SelectContent>
          </Select>
          <p v-else class="truncate text-sm font-medium">{{ display?.name }}</p>
        </div>

        <div v-if="faces.length" class="space-y-1.5">
          <Label>Face</Label>
          <Select v-model="face" :disabled="sending">
            <SelectTrigger aria-label="Face" class="w-full"><SelectValue /></SelectTrigger>
            <SelectContent>
              <SelectItem v-for="f in faces" :key="f.value" :value="f.value">
                {{ f.label }}
              </SelectItem>
            </SelectContent>
          </Select>
        </div>

        <!-- Exactly the raster the display will fetch. -->
        <div v-if="previewTarget">
          <DisplayPreview
            :target="previewTarget"
            :label="`Preview of ${card.name} on ${display?.name}`"
            class="mx-auto w-52"
          />
          <p v-if="!display?.panel" class="text-muted-foreground mt-1.5 text-center text-xs">
            This display hasn't checked in yet, so its screen may look a little different.
          </p>
        </div>

        <p v-if="replaces" class="text-muted-foreground text-xs">
          Replaces {{ replaces }}: a display shows only the last card you sent it.
        </p>
        <p v-if="sendError" class="text-destructive flex items-start gap-1.5 text-sm" role="alert">
          <TriangleAlert class="mt-0.5 size-4 shrink-0" /> {{ sendError }}
        </p>
        <div v-if="sent" class="flex items-start gap-2 text-sm" role="status">
          <Check class="text-success mt-0.5 size-4 shrink-0" />
          <p>
            Sent to {{ sent.name }}. It appears when the display next wakes, or press the display's
            button to wake it now.
            <RouterLink to="/card-displays" class="underline underline-offset-2">
              See your displays
            </RouterLink>
          </p>
        </div>

        <div class="flex justify-end gap-2">
          <DialogClose :class="buttonVariants({ variant: 'outline' })" type="button">
            {{ sent ? 'Done' : 'Cancel' }}
          </DialogClose>
          <Button v-if="!sent" type="submit" :disabled="!canSend">
            <LoaderCircle v-if="sending" class="size-4 animate-spin" />
            <Tablet v-else class="size-4" />
            Send
          </Button>
        </div>
      </form>
    </DialogContent>
  </Dialog>
</template>
