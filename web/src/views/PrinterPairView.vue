<script setup lang="ts">
import { computed } from 'vue'
import { Check, LoaderCircle, Printer, ShieldAlert, TriangleAlert } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import { Button, buttonVariants } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import PairingHelp from '@/components/printers/PairingHelp.vue'
import PrintersDisabledNotice from '@/components/printers/PrintersDisabledNotice.vue'
import { usePublicConfigQuery, usePrintersEnabled } from '@/composables/usePublicConfig'
import { MAX_PRINTER_NAME, usePrinterPairing } from '@/composables/usePrinterPairing'
import { printerModelLine, timeAgo } from '@/lib/printers'
import { usePageMeta } from '@/lib/seo'

// `/printers/pair` — approve the code a thermal printer printed (its QR lands here with
// `?code=`; requiresAuth carries the full path + query through sign-in). App-only, so noindex.
usePageMeta({ title: 'Pair a printer', canonicalPath: '/printers/pair', noindex: true })

const config = usePublicConfigQuery()
const printersEnabled = usePrintersEnabled()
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
} = usePrinterPairing()

const device = computed(() => preview.data.value ?? null)
const askedAgo = computed(() => timeAgo(device.value?.created_at ?? null))
const modelLine = computed(() =>
  device.value ? (printerModelLine(device.value) ?? 'Unknown model') : null,
)
</script>

<template>
  <div class="mx-auto max-w-xl px-4 py-12">
    <h1 class="flex items-center gap-2 text-3xl font-semibold tracking-tight">
      <Printer class="size-7" /> Pair a printer
    </h1>

    <div v-if="config.isPending.value" class="text-muted-foreground mt-8 flex gap-2 text-sm">
      <LoaderCircle class="size-4 animate-spin" /> Loading…
    </div>

    <PrintersDisabledNotice v-else-if="!printersEnabled" class="mt-8" />

    <!-- Paired -->
    <div v-else-if="paired" class="mt-8 space-y-4 rounded-xl border p-6">
      <p class="text-success flex items-center gap-2 font-medium">
        <Check class="size-5" /> “{{ paired.name }}” is paired.
      </p>
      <p class="text-muted-foreground text-sm">
        The printer picks up its credential within a few seconds. After that you'll find a
        <span class="text-foreground font-medium">Print</span> button on card pages.
      </p>
      <RouterLink to="/printers" :class="buttonVariants()">Manage printers</RouterLink>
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
              <p class="font-medium">Only approve a code that just came out of your own printer.</p>
              <p class="text-muted-foreground">
                Approving lets that device receive the print jobs you send from this account — and
                nothing else: it can't see your collection, decks or account details. If someone
                sent you this link or code, or you didn't just switch on a printer, don't approve
                it.
              </p>
            </div>
          </div>

          <div class="space-y-1.5">
            <Label for="printer-name">Name this printer</Label>
            <Input
              id="printer-name"
              v-model="name"
              :maxlength="MAX_PRINTER_NAME"
              autocomplete="off"
            />
          </div>

          <p
            v-if="approveError"
            class="text-destructive flex items-start gap-1.5 text-sm"
            role="alert"
          >
            <TriangleAlert class="mt-0.5 size-4 shrink-0" /> {{ approveError }}
          </p>

          <div class="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
            <Button variant="outline" type="button" @click="clearCode">Not my printer</Button>
            <Button type="submit" :disabled="!canApprove">
              <LoaderCircle v-if="approving" class="size-4 animate-spin" />
              Pair this printer
            </Button>
          </div>
        </form>
      </section>

      <!-- Manual entry -->
      <section v-else class="mt-8 space-y-6">
        <form class="space-y-3 rounded-xl border p-6" @submit.prevent="submitCode">
          <Label for="pairing-code">Code printed by your printer</Label>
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
          <PairingHelp />
        </div>
      </section>
    </template>
  </div>
</template>
