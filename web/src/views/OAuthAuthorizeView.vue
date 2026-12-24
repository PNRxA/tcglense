<script setup lang="ts">
import { computed } from 'vue'
import { Ban, Check, LoaderCircle, TriangleAlert } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import { Button, buttonVariants } from '@/components/ui/button'
import {
  Card,
  CardContent,
  CardDescription,
  CardFooter,
  CardHeader,
  CardTitle,
} from '@/components/ui/card'
import OAuthClientHost from '@/components/oauth/OAuthClientHost.vue'
import OAuthClientName from '@/components/oauth/OAuthClientName.vue'
import { useOAuthAuthorize } from '@/composables/useOAuthAuthorize'
import {
  accessDescriptions,
  CONNECTED_APPS_PATH,
  resourceKindConsentLine,
} from '@/lib/oauthConsent'
import { usePageMeta } from '@/lib/seo'
import { useAuthStore } from '@/stores/auth'

// The OAuth consent page OAuth clients send the user to — remote MCP clients (Claude,
// ChatGPT, …) and apps on the REST API (the `tcglense login` command-line client). The
// engine — and every rule about when this page may navigate — is useOAuthAuthorize; this
// file only renders its phases. Every server-supplied string (the app's self-reported
// name, the host, an error message) is interpolated as text, never as HTML, and nothing
// here navigates without a click.

usePageMeta({ title: 'Connect an app', canonicalPath: '/oauth/authorize', noindex: true })

const auth = useAuthStore()
const {
  phase,
  consent,
  clientError,
  errorMessage,
  wantsWrite,
  access,
  busy,
  pending,
  decisionError,
  approve,
  deny,
  returnToApp,
  retry,
} = useOAuthAuthorize()

// The wording follows the resource the grant is for (an assistant over MCP or an app on
// the REST API) — every string lives in lib/oauthConsent.
const kindLine = computed(() =>
  consent.value ? resourceKindConsentLine(consent.value.resource_kind) : '',
)
// What the app can see is granted either way, so it is shown once, above the choice; the
// choice is only whether it may also change things (each level a lead + compact list).
// A deployment with printers on also grants printing (and says so). The flag rides the
// preview itself, so the wording can never render without it.
const descriptions = computed(() =>
  accessDescriptions(consent.value?.resource_kind ?? 'mcp', {
    printers: consent.value?.printers ?? false,
  }),
)
const choices = computed(
  () =>
    [
      { value: 'read write', label: 'Allow changes', level: descriptions.value.write },
      {
        value: 'read',
        label: 'Read-only',
        level: { lead: 'It can view, but not change anything.', items: [] },
      },
    ] as const,
)
</script>

<template>
  <div
    class="flex min-h-[calc(100vh-3.5rem-var(--app-bottom-offset))] items-center justify-center px-4 py-12"
  >
    <Card class="w-full max-w-md min-w-0">
      <template v-if="phase === 'loading'">
        <CardHeader>
          <CardTitle class="text-2xl">Connect an app to TCGLense</CardTitle>
          <CardDescription>Checking the request…</CardDescription>
        </CardHeader>
        <CardContent class="flex justify-center py-4">
          <LoaderCircle class="text-muted-foreground size-6 animate-spin" />
        </CardContent>
      </template>

      <template v-else-if="phase === 'leaving'">
        <CardHeader>
          <CardTitle class="text-2xl">Returning to the app…</CardTitle>
          <CardDescription>You can close this tab once the app confirms.</CardDescription>
        </CardHeader>
        <CardContent class="flex justify-center py-4">
          <LoaderCircle class="text-muted-foreground size-6 animate-spin" />
        </CardContent>
      </template>

      <template v-else-if="phase === 'invalid'">
        <CardHeader>
          <CardTitle class="text-2xl">Invalid connection link</CardTitle>
          <CardDescription class="break-words">
            {{ errorMessage || 'This link is missing something an app needs to connect.' }}
          </CardDescription>
        </CardHeader>
        <CardContent>
          <p class="text-muted-foreground text-sm">
            This link can't be used to connect an app, and nothing was shared with it. Start the
            connection again from the app.
          </p>
          <p class="text-muted-foreground mt-2 text-sm" data-test="invalid-reconnect-hint">
            If it keeps happening, remove the connection (or connector) in the app and add it again:
            the app may be reusing an old registration this site no longer recognises.
          </p>
        </CardContent>
        <CardFooter>
          <RouterLink to="/" :class="buttonVariants({ variant: 'outline' })">Go home</RouterLink>
        </CardFooter>
      </template>

      <template v-else-if="phase === 'disabled'">
        <CardHeader>
          <CardTitle class="text-2xl">Can't connect apps here</CardTitle>
          <CardDescription>Connecting apps isn't enabled on this site.</CardDescription>
        </CardHeader>
        <CardFooter>
          <RouterLink to="/" :class="buttonVariants({ variant: 'outline' })">Go home</RouterLink>
        </CardFooter>
      </template>

      <template v-else-if="phase === 'error'">
        <CardHeader>
          <CardTitle class="text-2xl">Something went wrong</CardTitle>
          <CardDescription>
            We couldn't load this connection request. Nothing has been shared.
          </CardDescription>
        </CardHeader>
        <CardFooter class="flex gap-2">
          <RouterLink to="/" :class="buttonVariants({ variant: 'outline' })">Go home</RouterLink>
          <Button type="button" @click="retry">Try again</Button>
        </CardFooter>
      </template>

      <template v-else-if="phase === 'client-error' && clientError">
        <CardHeader>
          <CardTitle class="text-2xl">This app's request can't be completed</CardTitle>
          <CardDescription class="break-words">
            <OAuthClientName :name="clientError.client.name" />
            sent a connection request TCGLense can't complete. Nothing was shared and no access was
            granted.
          </CardDescription>
        </CardHeader>

        <CardContent class="flex flex-col gap-4">
          <div>
            <p class="text-sm font-medium">What was wrong with the request</p>
            <p
              class="text-muted-foreground mt-1 text-sm break-words"
              data-test="client-error-description"
            >
              {{ clientError.error_description }}
            </p>
          </div>

          <OAuthClientHost
            v-slot="{ loopback }"
            :client="clientError.client"
            label="The app asked for errors to be sent to"
          >
            <template v-if="loopback">
              An app running on this device. Going back only tells it the request failed.
            </template>
            <template v-else>
              Going back only tells the app the request failed. Only go back if you recognise this
              address and just started connecting the app.
            </template>
          </OAuthClientHost>

          <p class="text-muted-foreground text-sm">
            You don't have to go back — you can simply close this page.
          </p>
        </CardContent>

        <CardFooter>
          <Button
            type="button"
            variant="outline"
            class="w-full min-w-0"
            :disabled="busy"
            data-test="return-to-app"
            @click="returnToApp"
          >
            <span class="truncate">Return to {{ clientError.client.redirect_host }}</span>
          </Button>
        </CardFooter>
      </template>

      <template v-else-if="consent">
        <CardHeader>
          <CardTitle class="text-2xl">Connect an app to TCGLense</CardTitle>
          <CardDescription class="break-words">
            <OAuthClientName :name="consent.client.name" />
            wants to access your TCGLense account.
            <span class="mt-1 block" data-test="resource-kind">{{ kindLine }}</span>
          </CardDescription>
        </CardHeader>

        <CardContent class="flex flex-col gap-4">
          <OAuthClientHost
            v-slot="{ loopback }"
            :client="consent.client"
            label="You'll be sent back to"
          >
            <template v-if="loopback">
              An app running on this device. Only continue if you just started connecting it.
            </template>
            <template v-else>
              Only continue if you recognise this address and just started connecting the app.
            </template>
          </OAuthClientHost>

          <p v-if="auth.user" class="text-muted-foreground text-sm">
            Signed in as
            <span class="text-foreground font-medium break-all">{{ auth.user.email }}</span
            >.
          </p>

          <div data-test="access-read">
            <p class="mb-2 text-sm font-medium">What this app can do</p>
            <div class="text-muted-foreground flex items-start gap-2 text-sm">
              <Check class="text-success mt-0.5 size-4 shrink-0" aria-hidden="true" />
              <div class="min-w-0">
                <p>{{ descriptions.read.lead }}</p>
                <ul
                  v-if="descriptions.read.items.length"
                  class="mt-1 list-disc space-y-0.5 pl-4 text-xs"
                >
                  <li v-for="item in descriptions.read.items" :key="item">{{ item }}</li>
                </ul>
              </div>
            </div>
          </div>

          <fieldset v-if="wantsWrite" class="flex flex-col gap-2" data-test="access-write">
            <legend class="mb-2 text-sm font-medium">Can it make changes?</legend>
            <label
              v-for="choice in choices"
              :key="choice.value"
              class="has-[:checked]:border-primary has-[:checked]:bg-primary/5 flex cursor-pointer items-start gap-3 rounded-lg border p-3"
            >
              <input
                v-model="access"
                type="radio"
                name="oauth-access"
                :value="choice.value"
                class="accent-primary mt-1"
                :disabled="busy"
              />
              <span class="min-w-0">
                <span class="block text-sm font-medium">{{ choice.label }}</span>
                <span class="text-muted-foreground block text-xs">{{ choice.level.lead }}</span>
                <ul
                  v-if="choice.level.items.length"
                  class="text-muted-foreground mt-1 list-disc space-y-0.5 pl-4 text-xs"
                >
                  <li v-for="item in choice.level.items" :key="item">{{ item }}</li>
                </ul>
              </span>
            </label>
          </fieldset>
          <p v-else class="text-muted-foreground -mt-2 pl-6 text-sm">It can't change anything.</p>

          <p
            v-if="descriptions.notGranted"
            class="text-muted-foreground flex items-start gap-2 text-xs"
            data-test="access-not-granted"
          >
            <Ban class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
            <span class="min-w-0">{{ descriptions.notGranted }}</span>
          </p>

          <p class="text-muted-foreground text-xs">
            You can disconnect it at any time from your
            <RouterLink :to="CONNECTED_APPS_PATH" class="text-primary underline underline-offset-2">
              connected apps</RouterLink
            >.
          </p>

          <p
            v-if="decisionError"
            class="text-destructive flex items-start gap-1.5 text-sm"
            role="alert"
          >
            <TriangleAlert class="mt-0.5 size-4 shrink-0" />
            <span>{{ decisionError }}</span>
          </p>
        </CardContent>

        <CardFooter class="flex gap-2">
          <Button
            type="button"
            variant="outline"
            class="flex-1"
            :disabled="busy"
            data-test="deny"
            @click="deny"
          >
            <LoaderCircle v-if="pending === 'deny'" class="animate-spin" />
            Deny
          </Button>
          <Button
            type="button"
            class="flex-1"
            :disabled="busy"
            data-test="approve"
            @click="approve"
          >
            <LoaderCircle v-if="pending === 'approve'" class="animate-spin" />
            Allow
          </Button>
        </CardFooter>
      </template>
    </Card>
  </div>
</template>
