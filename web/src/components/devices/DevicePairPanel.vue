<script setup lang="ts">
import { computed } from 'vue'
import { Check, LoaderCircle, ShieldAlert, TriangleAlert } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { MAX_DEVICE_NAME, type DevicePairing } from '@/composables/useDevicePairing'
import { deviceModelLine, timeAgo } from '@/lib/devices'

// The body of a `/<kind>/pair` page, shared by every paired-device kind: the manual code entry,
// the preview of the device asking (with the "only your own device" warning), naming and
// approving it, and the paired state. The kind supplies the engine (`useDevicePairing`), its
// noun, and its own words through slots: `warning` (what approving lets the device do),
// `paired` (what happens next) and `help` (where a code comes from).
const props = defineProps<{
  pairing: DevicePairing<{ name: string }>
  /** "printer" / "life counter" / "card display". */
  noun: string
  /** Label of the manual code field ("Code printed by your printer"). */
  codeLabel: string
}>()

const {
  input,
  inputShaped,
  code,
  name,
  preview,
  previewError,
  approving,
  approveError,
  canApprove,
  paired,
  submitCode,
  clearCode,
  confirm,
} = props.pairing

const device = computed(() => preview.data.value ?? null)
const askedAgo = computed(() => timeAgo(device.value?.created_at ?? null))
const modelLine = computed(() =>
  device.value ? (deviceModelLine(device.value) ?? 'Unknown model') : null,
)
</script>

<template>
  <!-- Paired -->
  <div v-if="paired" class="mt-8 space-y-4 rounded-xl border p-6">
    <p class="text-success flex items-center gap-2 font-medium">
      <Check class="size-5" /> “{{ paired.name }}” is paired.
    </p>
    <slot name="paired" />
  </div>

  <template v-else>
    <!-- A code is being checked or shown -->
    <section v-if="code" class="mt-8 space-y-4">
      <div v-if="preview.isPending.value" class="text-muted-foreground flex gap-2 text-sm">
        <LoaderCircle class="size-4 animate-spin" /> Checking code {{ code }}…
      </div>

      <div v-else-if="previewError" class="space-y-3 rounded-xl border p-6" role="alert">
        <p class="text-destructive flex items-start gap-2 text-sm">
          <TriangleAlert class="mt-0.5 size-4 shrink-0" /> {{ previewError }}
        </p>
        <Button variant="outline" size="sm" type="button" @click="clearCode">
          Enter a different code
        </Button>
      </div>

      <form v-else-if="device" class="space-y-5 rounded-xl border p-6" @submit.prevent="confirm">
        <div>
          <p class="text-muted-foreground text-xs tracking-wide uppercase">Pairing code</p>
          <p class="font-mono text-2xl font-semibold tracking-widest">{{ code }}</p>
        </div>
        <dl class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
          <dt class="text-muted-foreground">Device</dt>
          <dd>{{ modelLine }}</dd>
          <dt class="text-muted-foreground">Asked</dt>
          <dd>{{ askedAgo ?? 'just now' }}</dd>
        </dl>

        <div class="bg-warning/10 border-warning/40 flex gap-3 rounded-lg border p-4 text-sm">
          <ShieldAlert class="text-warning mt-0.5 size-5 shrink-0" />
          <div class="space-y-1.5">
            <p class="font-medium">
              Only approve a code that just appeared on your own {{ noun }}.
            </p>
            <p class="text-muted-foreground"><slot name="warning" /></p>
          </div>
        </div>

        <div class="space-y-1.5">
          <Label for="device-name">Name this {{ noun }}</Label>
          <Input id="device-name" v-model="name" :maxlength="MAX_DEVICE_NAME" autocomplete="off" />
        </div>

        <p
          v-if="approveError"
          class="text-destructive flex items-start gap-1.5 text-sm"
          role="alert"
        >
          <TriangleAlert class="mt-0.5 size-4 shrink-0" /> {{ approveError }}
        </p>

        <div class="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
          <Button variant="outline" type="button" @click="clearCode">Not my {{ noun }}</Button>
          <Button type="submit" :disabled="!canApprove">
            <LoaderCircle v-if="approving" class="size-4 animate-spin" />
            Pair this {{ noun }}
          </Button>
        </div>
      </form>
    </section>

    <!-- Manual entry -->
    <section v-else class="mt-8 space-y-6">
      <form class="space-y-3 rounded-xl border p-6" @submit.prevent="submitCode">
        <Label for="pairing-code">{{ codeLabel }}</Label>
        <div class="flex gap-2">
          <Input
            id="pairing-code"
            v-model="input"
            placeholder="ABCD-EFGH"
            autocomplete="off"
            autocapitalize="characters"
            spellcheck="false"
            class="font-mono tracking-widest uppercase"
          />
          <Button type="submit" :disabled="!inputShaped">Continue</Button>
        </div>
        <p class="text-muted-foreground text-xs">
          Eight letters and digits; dashes, spaces and case don't matter.
        </p>
      </form>
      <div>
        <h2 class="mb-2 font-semibold">Where do I get a code?</h2>
        <slot name="help" />
      </div>
    </section>
  </template>
</template>
