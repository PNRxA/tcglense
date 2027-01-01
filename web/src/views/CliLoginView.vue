<script setup lang="ts">
import { computed, ref } from 'vue'
import { Loader2 } from '@lucide/vue'
import { useRoute, useRouter } from 'vue-router'
import { Button } from '@/components/ui/button'
import {
  Card,
  CardContent,
  CardDescription,
  CardFooter,
  CardHeader,
  CardTitle,
} from '@/components/ui/card'
import { useCliAuthorizeMutation } from '@/composables/useCliAuth'
import { usePublicConfigQuery } from '@/composables/usePublicConfig'
import { ApiError } from '@/lib/api'
import { leaveSite } from '@/lib/externalNavigation'
import { usePageMeta } from '@/lib/seo'
import { appCallbackRedirectUri, loopbackRedirectUri } from '@/lib/utils'
import { useAuthStore } from '@/stores/auth'

const route = useRoute()
const router = useRouter()
const auth = useAuthStore()
const authorize = useCliAuthorizeMutation()
const config = usePublicConfigQuery()

const error = ref<string | null>(null)
// Set once the user has decided: where the browser was sent.
const returned = ref<{ url: string; toApp: boolean } | null>(null)

function queryString(key: string): string {
  const v = route.query[key]
  return typeof v === 'string' ? v : ''
}

// The CLI's loopback redirect target — validated to an http loopback address
// (see `loopbackRedirectUri`). We hand it straight to `window.location`, so it is
// deliberately NOT the app router's `redirect` guard param (which is for internal
// paths); validating it to loopback is what keeps the one-time code local.
const loopbackRedirect = computed<string | null>(() =>
  loopbackRedirectUri(route.query.redirect_uri),
)

// The packaged app's callback: only one the server lists, matched exactly, and only when the
// link isn't the CLI's. The server checks it again before it mints a code.
const appCallback = computed<string | null>(() =>
  loopbackRedirect.value
    ? null
    : appCallbackRedirectUri(
        route.query.redirect_uri,
        config.data.value?.app_auth_redirect_uris ?? [],
      ),
)
const redirectTarget = computed(() => loopbackRedirect.value ?? appCallback.value)
// Only the server's list can tell an app callback from a bad link, so wait for it.
const checkingLink = computed(() => !loopbackRedirect.value && config.isPending.value)
// Named on the consent card: this is what opens, whatever the link claims.
const appTarget = computed(() => {
  if (!appCallback.value) return null
  const { protocol, host } = new URL(appCallback.value)
  return protocol === 'https:' ? host : protocol.slice(0, -1)
})

usePageMeta({
  title: () => (appCallback.value ? 'Sign in to the app' : 'Authorize the CLI'),
  canonicalPath: '/cli-login',
  noindex: true,
})

const codeChallenge = computed(() => queryString('code_challenge'))
const state = computed(() => queryString('state'))
const deviceName = computed(() => {
  const name = queryString('name').trim()
  return name.length > 0 ? name.slice(0, 100) : 'a command-line device'
})

const paramError = computed<string | null>(() => {
  if (!redirectTarget.value && config.isError.value) {
    return 'This sign-in link could not be checked. Reload the page to try again.'
  }
  if (!redirectTarget.value) return 'This sign-in link is missing a valid local redirect address.'
  if (!/^[0-9a-fA-F]{64}$/.test(codeChallenge.value)) {
    return 'This sign-in link is missing its security challenge.'
  }
  if (!state.value) return 'This sign-in link is incomplete.'
  return null
})

function returnTo(target: string, toApp: boolean, params: Record<string, string>) {
  const url = new URL(target)
  for (const [key, value] of Object.entries(params)) url.searchParams.set(key, value)
  returned.value = { url: url.toString(), toApp }
  leaveSite(returned.value.url)
}

async function onAuthorize() {
  // Read once: the code must go where it was authorized for, even if the config is refetched
  // (or the link changes) while the request is out.
  const target = redirectTarget.value
  const app = appCallback.value
  const sentState = state.value
  if (paramError.value || !target || authorize.isPending.value) return
  error.value = null
  try {
    const res = await authorize.mutateAsync({
      code_challenge: codeChallenge.value,
      ...(app
        ? { client_name: 'TCGLense app', redirect_uri: app }
        : { client_name: deviceName.value }),
    })
    returnTo(target, app !== null, { code: res.code, state: sentState })
  } catch (err) {
    error.value =
      err instanceof ApiError ? err.message : 'Could not authorize the device. Please try again.'
  }
}

function onCancel() {
  if (!redirectTarget.value) {
    void router.push('/')
    return
  }
  // Tell the waiting CLI (or app) the request was declined, so it exits cleanly.
  returnTo(redirectTarget.value, appCallback.value !== null, {
    error: 'access_denied',
    state: state.value,
  })
}
</script>

<template>
  <div
    class="flex min-h-[calc(100vh-3.5rem-var(--app-bottom-offset))] items-center justify-center px-4 py-12"
  >
    <Card class="w-full max-w-sm">
      <template v-if="returned?.toApp">
        <CardHeader>
          <CardTitle class="text-2xl">Returning to the app...</CardTitle>
          <CardDescription>
            If it doesn't open by itself, use the button. Then you can close this tab.
          </CardDescription>
        </CardHeader>
        <CardFooter>
          <!-- Some browsers open another app only on a tap, not after the request above. -->
          <Button class="flex-1" data-test="open-app" @click="leaveSite(returned.url)">
            Open the app
          </Button>
        </CardFooter>
      </template>

      <template v-else-if="returned">
        <CardHeader>
          <CardTitle class="text-2xl">Returning to the CLI...</CardTitle>
          <CardDescription> You can close this tab and return to your terminal. </CardDescription>
        </CardHeader>
        <CardContent class="flex justify-center py-4">
          <Loader2 class="text-muted-foreground size-6 animate-spin" />
        </CardContent>
      </template>

      <template v-else-if="checkingLink">
        <CardHeader>
          <CardTitle class="text-2xl">Checking the sign-in link...</CardTitle>
        </CardHeader>
        <CardContent class="flex justify-center py-4">
          <Loader2 class="text-muted-foreground size-6 animate-spin" />
        </CardContent>
      </template>

      <template v-else-if="paramError">
        <CardHeader>
          <CardTitle class="text-2xl">Invalid sign-in link</CardTitle>
          <CardDescription>{{ paramError }}</CardDescription>
        </CardHeader>
        <CardContent>
          <p class="text-muted-foreground text-sm">
            Start again from your terminal with
            <code class="bg-muted rounded px-1 py-0.5">tcglense login</code
            ><template v-if="config.data.value?.app_auth_redirect_uris?.length">
              or from the TCGLense app</template
            >.
          </p>
        </CardContent>
      </template>

      <template v-else>
        <CardHeader>
          <CardTitle class="text-2xl">
            {{ appCallback ? 'Sign in to the TCGLense app' : 'Authorize the CLI' }}
          </CardTitle>
          <CardDescription v-if="appCallback">
            The TCGLense app on this device wants to sign in to your account.
          </CardDescription>
          <CardDescription v-else>
            <strong class="text-foreground">{{ deviceName }}</strong> wants to sign in to your
            TCGLense account.
          </CardDescription>
        </CardHeader>
        <CardContent class="flex flex-col gap-3">
          <p v-if="auth.user" class="text-muted-foreground text-sm">
            Signed in as <span class="text-foreground font-medium">{{ auth.user.email }}</span
            >.
          </p>
          <template v-if="appCallback">
            <p class="text-muted-foreground text-sm">
              Continuing opens
              <code class="bg-muted rounded px-1 py-0.5 break-all" data-test="app-target">{{
                appTarget
              }}</code>
              and gives it full access to your account — the same as signing in, including managing
              API keys.
            </p>
            <p class="text-muted-foreground text-sm">
              Only continue if you just tapped “Sign in” in the TCGLense app yourself. If a message,
              a website or another app brought you here, cancel.
            </p>
          </template>
          <p v-else class="text-muted-foreground text-sm">
            Approving grants this device full access to your account — the same as signing in,
            including managing API keys. Only continue if you just started
            <code class="bg-muted rounded px-1 py-0.5">tcglense login</code> yourself.
          </p>
          <p v-if="error" class="text-destructive text-sm" role="alert">{{ error }}</p>
        </CardContent>
        <CardFooter class="flex gap-2">
          <Button
            variant="outline"
            class="flex-1"
            data-test="cancel"
            :disabled="authorize.isPending.value"
            @click="onCancel"
          >
            Cancel
          </Button>
          <Button
            class="flex-1"
            data-test="authorize"
            :disabled="authorize.isPending.value"
            @click="onAuthorize"
          >
            <Loader2 v-if="authorize.isPending.value" class="animate-spin" />
            <template v-if="appCallback">
              {{ authorize.isPending.value ? 'Signing in...' : 'Sign in to the app' }}
            </template>
            <template v-else>
              {{ authorize.isPending.value ? 'Authorizing...' : 'Authorize' }}
            </template>
          </Button>
        </CardFooter>
      </template>
    </Card>
  </div>
</template>
