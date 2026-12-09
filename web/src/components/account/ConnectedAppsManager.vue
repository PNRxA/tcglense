<script setup lang="ts">
import { computed, nextTick, ref, useTemplateRef, watch } from 'vue'
import { useRoute } from 'vue-router'
import { Cable, Check, Copy, LoaderCircle, Trash2, TriangleAlert } from '@lucide/vue'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'
import StaleNotice from '@/components/cards/StaleNotice.vue'
import { Button, buttonVariants } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { useOAuthGrantsQuery, useRevokeOAuthGrantMutation } from '@/composables/useOAuthGrants'
import { useOAuthEnabled, usePublicConfigQuery } from '@/composables/usePublicConfig'
import { ApiError } from '@/lib/api'
import type { OAuthGrantInfo } from '@/lib/api/generated'
import { CONNECTED_APPS_ID, grantAccessLabel, resourceKindLabel } from '@/lib/oauthConsent'

// The API & apps page's "Connected apps" card: the OAuth clients the user approved on the consent
// page — assistants over MCP (Claude, ChatGPT, …) and apps on the REST API (the
// `tcglense login` command-line client) — each labelled with its kind and
// revocable. ApiKeysManager's card / list / revoke-confirm shape. When the site has OAuth
// off the list endpoint 404s and the card renders nothing at all; when GET /api/config says
// `oauth_enabled` the card shows at once with a loading line instead of popping in once the
// list answers. OAuth can be on with MCP off, so the MCP URL + connector instructions show
// only when the config says `mcp_enabled`. The app's self-reported name is untrusted text,
// wrapped in `<bdi>` so a direction override in it can't reorder the text around it.

const grantsQuery = useOAuthGrantsQuery()
const revokeMutation = useRevokeOAuthGrantMutation()

const grants = computed<OAuthGrantInfo[]>(() => grantsQuery.data.value?.data ?? [])
const disabled = computed(
  () => grantsQuery.error.value instanceof ApiError && grantsQuery.error.value.status === 404,
)
// The list's answer is known (a 404 — OAuth off — is an answer meaning "render nothing").
const answered = computed(
  () => grantsQuery.data.value !== undefined || (grantsQuery.isError.value && !disabled.value),
)
// Display-only hint from GET /api/config; the 404 above stays the source of truth. With it
// on, the card shows its loading line while the list is pending. Off, not yet answered, or
// an older field-less config: hidden until the list answers, so a disabled site never
// flashes the card.
const oauthEnabled = useOAuthEnabled()
const visible = computed(
  () => answered.value || (oauthEnabled.value && grantsQuery.isPending.value && !disabled.value),
)

// The `/integrations#connected-apps` deep link (`CONNECTED_APPS_PATH`). The router's hash
// scroll runs once, right after navigation — before the list has answered, while this card
// is hidden or only its loading line — so it finds nothing, or a layout about to change, to
// scroll to. Scroll here instead, the first time the list's answer is laid out, and only
// once: a later refetch or re-render never yanks the page back.
const route = useRoute()
const cardRef = useTemplateRef<{ $el: HTMLElement }>('card')
let landed = false
watch(
  answered,
  async (isAnswered) => {
    if (!isAnswered || landed || route.hash !== `#${CONNECTED_APPS_ID}`) return
    landed = true
    await nextTick()
    cardRef.value?.$el.scrollIntoView({ block: 'start' })
  },
  { immediate: true },
)

// Off until the config answers: a loading, failed or older (field-less) config never
// flashes the MCP block. The URL is the server's canonical one (`PUBLIC_SITE_URL`, the
// `resource` its MCP metadata names) — never composed from this page's origin, which
// differs when the site answers on a second host and would then not match.
const configQuery = usePublicConfigQuery()
const mcpUrl = computed(() => {
  const config = configQuery.data.value
  return config?.mcp_enabled === true && config.mcp_url ? config.mcp_url : null
})
const mcpEnabled = computed(() => mcpUrl.value !== null)

const copied = ref(false)

async function copyUrl() {
  if (!mcpUrl.value) return
  try {
    await navigator.clipboard.writeText(mcpUrl.value)
    copied.value = true
    setTimeout(() => {
      copied.value = false
    }, 2000)
  } catch {
    // Clipboard blocked (insecure origin, denied permission): the URL stays on screen
    // and selectable, so there's nothing to surface.
  }
}

// ---- Revoke flow ----
const revokeTarget = ref<OAuthGrantInfo | null>(null)
// Held separately so the confirmation text stays stable while the dialog animates out.
const revokeName = ref('')
const revokeError = ref<string | null>(null)
const revokeOpen = computed({
  get: () => revokeTarget.value !== null,
  set: (open: boolean) => {
    if (!open) {
      revokeTarget.value = null
      revokeError.value = null
    }
  },
})

function appName(grant: OAuthGrantInfo): string {
  return grant.client_name ?? 'Unnamed app'
}

function openRevoke(grant: OAuthGrantInfo) {
  revokeTarget.value = grant
  revokeName.value = appName(grant)
  revokeError.value = null
}

async function confirmRevoke() {
  const target = revokeTarget.value
  if (!target) return
  revokeError.value = null
  try {
    await revokeMutation.mutateAsync(target.id)
    revokeTarget.value = null
  } catch (err) {
    revokeError.value =
      err instanceof ApiError ? err.message : 'Could not disconnect the app. Please try again.'
  }
}

function formatDate(ts: string): string {
  const date = new Date(ts)
  if (Number.isNaN(date.getTime())) return '—'
  return date.toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' })
}

function accessChip(scope: string): string {
  return scope.split(' ').includes('write') ? 'bg-warning/15 text-warning' : 'bg-info/15 text-info'
}
</script>

<template>
  <Card
    v-if="visible"
    :id="CONNECTED_APPS_ID"
    ref="card"
    class="scroll-mt-4"
    data-test="connected-apps"
  >
    <CardHeader>
      <CardTitle class="flex items-center gap-2 text-xl">
        <Cable class="size-5" />
        Connected apps
      </CardTitle>
      <CardDescription class="mt-1 space-y-2">
        <span class="block">
          Apps you approve to use your TCGLense account appear here, such as the
          <span class="whitespace-nowrap">command-line</span> client after
          <code class="font-mono text-xs whitespace-nowrap">tcglense login</code>.
        </span>
        <template v-if="mcpEnabled">
          <span class="block" data-test="mcp-instructions">
            To use TCGLense from an AI assistant, add this URL as a custom connector in Claude or
            ChatGPT and approve the sign-in:
          </span>
          <span class="flex items-center gap-2" data-test="mcp-url">
            <code
              class="bg-background text-foreground min-w-0 flex-1 overflow-x-auto rounded-md border px-2 py-1.5 font-mono text-xs whitespace-nowrap"
              >{{ mcpUrl }}</code
            >
            <Button variant="outline" size="sm" type="button" @click="copyUrl">
              <component :is="copied ? Check : Copy" class="size-4" />
              {{ copied ? 'Copied' : 'Copy' }}
            </Button>
          </span>
        </template>
      </CardDescription>
    </CardHeader>

    <CardContent class="space-y-4">
      <StaleNotice
        v-if="grantsQuery.isRefetchError.value"
        label="Couldn't refresh — showing your last loaded apps."
      />

      <p
        v-if="grantsQuery.isPending.value"
        class="text-muted-foreground text-sm"
        data-test="connected-apps-loading"
      >
        Loading connected apps…
      </p>

      <p
        v-else-if="grantsQuery.isLoadingError.value"
        class="text-destructive flex items-center gap-1.5 text-sm"
        role="alert"
      >
        <TriangleAlert class="size-4" />
        Couldn't load your connected apps.
      </p>

      <p v-else-if="grants.length === 0" class="text-muted-foreground text-sm">
        No apps connected yet.
      </p>

      <ul v-else class="divide-border divide-y">
        <li
          v-for="grant in grants"
          :key="grant.id"
          class="flex flex-wrap items-center justify-between gap-3 py-3"
        >
          <div class="min-w-0 flex-1">
            <div class="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
              <span class="max-w-full min-w-0 truncate text-sm font-medium"
                ><bdi>{{ appName(grant) }}</bdi></span
              >
              <span
                class="rounded px-1.5 py-0.5 text-xs font-medium whitespace-nowrap"
                :class="accessChip(grant.scope)"
              >
                {{ grantAccessLabel(grant.scope) }}
              </span>
              <span
                class="bg-muted text-muted-foreground rounded px-1.5 py-0.5 text-xs whitespace-nowrap"
                data-test="resource-kind"
              >
                {{ resourceKindLabel(grant.resource_kind) }}
              </span>
            </div>
            <div class="text-muted-foreground mt-0.5 flex flex-wrap gap-x-3 gap-y-0.5 text-xs">
              <span class="min-w-0 font-mono break-all">{{ grant.redirect_host }}</span>
              <span>Connected {{ formatDate(grant.created_at) }}</span>
              <span>
                {{
                  grant.last_used_at ? `Last used ${formatDate(grant.last_used_at)}` : 'Never used'
                }}
              </span>
            </div>
          </div>
          <Button
            variant="ghost"
            size="sm"
            type="button"
            class="text-muted-foreground hover:text-destructive"
            @click="openRevoke(grant)"
          >
            <Trash2 class="size-4" />
            Revoke
          </Button>
        </li>
      </ul>
    </CardContent>

    <Dialog v-model:open="revokeOpen">
      <DialogContent class="bg-background w-[min(92vw,26rem)] rounded-xl border p-6 shadow-xl">
        <DialogTitle class="text-lg font-semibold">Disconnect this app?</DialogTitle>
        <DialogDescription class="text-muted-foreground mt-1 text-sm break-words">
          “<bdi>{{ revokeName }}</bdi
          >” will immediately lose access to your account. To use it again you'll need to reconnect
          it and approve it again.
        </DialogDescription>
        <p
          v-if="revokeError"
          class="text-destructive mt-3 flex items-start gap-1.5 text-sm"
          role="alert"
        >
          <TriangleAlert class="mt-0.5 size-4 shrink-0" />
          <span>{{ revokeError }}</span>
        </p>
        <div class="mt-5 flex justify-end gap-2">
          <DialogClose :class="buttonVariants({ variant: 'outline' })" type="button">
            Cancel
          </DialogClose>
          <Button
            variant="destructive"
            type="button"
            :disabled="revokeMutation.isPending.value"
            @click="confirmRevoke"
          >
            <LoaderCircle v-if="revokeMutation.isPending.value" class="animate-spin" />
            Revoke access
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  </Card>
</template>
