<script setup lang="ts">
import { computed, useId } from 'vue'
import { LoaderCircle, Mic, Printer as PrinterIcon, Square, WandSparkles } from '@lucide/vue'
import { Button, buttonVariants } from '@/components/ui/button'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import PrintProposalRow from '@/components/printers/PrintProposalRow.vue'
import { usePrintAssistant } from '@/composables/usePrintAssistant'
import { usePrintAssistantVoiceEnabled } from '@/composables/usePublicConfig'
import { canRecordVoice } from '@/composables/useVoiceRecorder'
import { MAX_ASSIST_REQUEST_CHARS } from '@/lib/api'

// "What should I print?": a request in plain words, typed or spoken, turned into prints the
// user looks over and then prints. Opened from `/printers` and from a running life-counter
// game, whose decks it can then look at. The engine is `usePrintAssistant`.
const props = withDefaults(defineProps<{ game?: string; lifeSessionId?: number }>(), {
  game: 'mtg',
  lifeSessionId: undefined,
})
const open = defineModel<boolean>('open', { default: false })

const context = computed(() => ({ game: props.game, lifeSessionId: props.lifeSessionId }))
const assistant = usePrintAssistant(open, context)
const { text, phase, answer, error, recording, busy, canAsk, list } = assistant
const { items, printers, printer, selectedId, printing, canPrint } = list

const voiceEnabled = usePrintAssistantVoiceEnabled()
const canSpeak = computed(() => voiceEnabled.value && canRecordVoice())
const listening = computed(() => recording.value === 'recording')

/** Nothing to start or stop. Said with `aria-disabled` (the engine ignores the click), so the
 *  button keeps the focus while the request it began is answered. */
const micBusy = computed(
  () => recording.value === 'stopping' || (recording.value === 'idle' && busy.value),
)

const fieldId = useId()

/** What is going on, for the eye and the screen reader alike. */
const progress = computed(() => {
  if (recording.value === 'starting') return 'Waiting for the microphone…'
  if (recording.value === 'recording') return 'Listening. Tap the button again when you’re done.'
  if (recording.value === 'stopping' || phase.value === 'transcribing') {
    return 'Working out what you said…'
  }
  return phase.value === 'asking' ? 'Looking for it…' : null
})

// On a touch screen the panel takes focus rather than the field, so the keyboard doesn't cover
// the microphone and the examples before they have been seen.
function focusOnOpen(event: Event) {
  if (!(window.matchMedia?.('(pointer: coarse)').matches ?? false)) return
  event.preventDefault()
  ;(event.currentTarget as HTMLElement | null)?.focus()
}
</script>

<template>
  <Dialog v-model:open="open">
    <!-- Pinned at the top: the answer grows downward, never moving the field or the
         microphone from under a finger. Only the part above the footer scrolls, so Print and
         what it prints on stay in view. -->
    <DialogContent
      anchor="top"
      class="bg-background flex max-h-[90svh] w-[min(94vw,30rem)] flex-col overflow-hidden rounded-xl border shadow-xl"
      @open-auto-focus="focusOnOpen"
    >
      <div class="min-h-0 flex-1 overflow-y-auto overscroll-contain p-4 sm:p-6">
        <DialogTitle class="flex items-center gap-2 text-lg font-semibold">
          <WandSparkles class="size-5" /> Ask for a print
        </DialogTitle>
        <DialogDescription class="text-muted-foreground mt-1 text-sm">
          Name a token, a card or a helper like the Monarch. You check it before anything prints.
        </DialogDescription>

        <form class="mt-4 space-y-2" @submit.prevent="assistant.ask">
          <Label :for="fieldId">What should I print?</Label>
          <div class="flex gap-2">
            <Input
              :id="fieldId"
              v-model="text"
              class="h-11 md:h-9"
              placeholder="A random human token"
              autocomplete="off"
              enterkeyhint="search"
              :maxlength="MAX_ASSIST_REQUEST_CHARS"
              :readonly="busy"
            />
            <Button
              v-if="canSpeak"
              type="button"
              size="icon"
              class="size-11 shrink-0 aria-disabled:opacity-50 md:size-9"
              :variant="listening ? 'destructive' : 'outline'"
              :aria-label="recording === 'idle' ? 'Ask by voice' : 'Stop recording'"
              :aria-disabled="micBusy"
              @click="assistant.toggleRecording"
            >
              <Mic v-if="recording === 'idle'" class="size-4" />
              <Square v-else class="size-4" />
            </Button>
            <Button type="submit" class="h-11 shrink-0 md:h-9" :disabled="!canAsk">Find</Button>
          </div>
          <p class="text-muted-foreground text-xs">
            <template v-if="lifeSessionId !== undefined">
              Your request is sent to Anthropic’s Claude, along with this game’s player names and
              decks and what it looks up.
              <template v-if="canSpeak">
                A recording, with the names of tokens those decks make, is sent to ElevenLabs to be
                written out.
              </template>
            </template>
            <template v-else>
              Your request is sent to Anthropic’s Claude, along with what it looks up, such as your
              decks.
              <template v-if="canSpeak">
                A recording is sent to ElevenLabs to be written out.
              </template>
            </template>
          </p>
        </form>

        <!-- Always here, so a screen reader hears it change. -->
        <div class="mt-3 text-sm" role="status" aria-live="polite">
          <p v-if="progress" class="text-muted-foreground flex items-center gap-2">
            <span
              v-if="listening"
              class="bg-destructive size-2.5 shrink-0 animate-pulse rounded-full motion-reduce:animate-none"
              aria-hidden="true"
            />
            <LoaderCircle v-else class="size-4 shrink-0 animate-spin" aria-hidden="true" />
            {{ progress }}
          </p>
          <p v-else-if="answer" class="whitespace-pre-line">{{ answer }}</p>
        </div>
        <p v-if="error" class="text-destructive mt-3 text-sm" role="alert">{{ error }}</p>

        <ul v-if="items.length > 0" class="mt-2 divide-y" aria-label="Prints to check">
          <PrintProposalRow
            v-for="item in items"
            :key="item.key"
            v-model:copies="item.copies"
            :item="item"
            :game="game"
            @remove="list.remove(item.key)"
          />
        </ul>
      </div>

      <div class="shrink-0 border-t px-4 py-3 sm:px-6">
        <div v-if="items.length > 0" class="mb-3 space-y-1.5">
          <template v-if="printers.length > 1">
            <Label>Printer</Label>
            <Select v-model="selectedId" :disabled="printing">
              <SelectTrigger aria-label="Printer" class="w-full"><SelectValue /></SelectTrigger>
              <SelectContent>
                <SelectItem v-for="p in printers" :key="p.id" :value="String(p.id)">
                  {{ p.name }}{{ p.online ? '' : ' (offline)' }}
                </SelectItem>
              </SelectContent>
            </Select>
          </template>
          <p v-if="printer && !printer.online" class="text-muted-foreground text-xs">
            {{ printer.name }} is offline. A print waits in its queue for 10 minutes, then expires.
          </p>
        </div>

        <div class="flex justify-end gap-2">
          <DialogClose :class="buttonVariants({ variant: 'outline' })" type="button">
            Close
          </DialogClose>
          <Button
            v-if="items.length > 0"
            type="button"
            :disabled="!canPrint || busy"
            @click="list.print"
          >
            <LoaderCircle v-if="printing" class="size-4 animate-spin" />
            <PrinterIcon v-else class="size-4" />
            Print
          </Button>
        </div>
      </div>
    </DialogContent>
  </Dialog>
</template>
