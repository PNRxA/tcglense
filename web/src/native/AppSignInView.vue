<script setup lang="ts">
import { computed, watch } from 'vue'
import { Loader2 } from '@lucide/vue'
import { useRoute, useRouter } from 'vue-router'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { usePageMeta } from '@/lib/seo'
import { safeInternalPath } from '@/lib/utils'
import { useAuthStore } from '@/stores/auth'
import { cancelSignIn, reopenSignIn, signInPhase, startSignIn } from './signIn'

// The app's `/login`. The site's forms can't run here (Turnstile only answers on the site's own
// host), so both signing in and signing up happen in the system browser.
const route = useRoute()
const router = useRouter()
const auth = useAuthStore()

usePageMeta({ title: 'Sign in', canonicalPath: '/login', noindex: true })

const returnTo = computed(() =>
  typeof route.query.redirect === 'string' ? route.query.redirect : null,
)
const wantsAccount = computed(() => route.query.register === '1')
const start = (register: boolean) => startSignIn({ returnTo: returnTo.value, register })

// The stored session came back while this screen was up ("Try again", or the shell's own retry).
// A browser sign-in goes on by itself, and sync is what tells the two apart: its phase is still
// `finishing` at the moment the store changes.
watch(
  () => auth.isAuthenticated,
  (signedIn) => {
    if (!signedIn || signInPhase.value.kind === 'finishing') return
    void cancelSignIn()
    void router.replace(safeInternalPath(returnTo.value) ?? '/')
  },
  { immediate: true, flush: 'sync' },
)
</script>

<template>
  <div
    class="flex min-h-[calc(100vh-3.5rem-var(--app-bottom-offset))] items-center justify-center px-4 py-12"
  >
    <Card class="w-full max-w-sm">
      <CardHeader>
        <CardTitle class="text-2xl">
          {{ wantsAccount ? 'Create your account' : 'Welcome back' }}
        </CardTitle>
        <CardDescription>
          TCGLense opens in your browser. When you're done there, you come back to the app signed
          in.
        </CardDescription>
      </CardHeader>
      <CardContent class="flex flex-col gap-3">
        <div
          v-if="auth.restoreRecoverable"
          class="bg-warning/15 text-warning rounded-md px-3 py-2 text-sm"
          role="status"
        >
          You may still be signed in, but the server could not be reached.
          <button type="button" class="font-medium underline" @click="auth.tryRestore()">
            Try again
          </button>
        </div>
        <p v-if="signInPhase.kind === 'failed'" class="text-destructive text-sm" role="alert">
          {{ signInPhase.message }}
        </p>

        <p
          v-if="signInPhase.kind === 'finishing'"
          class="text-muted-foreground flex items-center gap-2 text-sm"
          role="status"
        >
          <Loader2 class="size-4 animate-spin" aria-hidden="true" /> Signing you in...
        </p>
        <template v-else-if="signInPhase.kind === 'starting'">
          <p class="text-muted-foreground flex items-center gap-2 text-sm" role="status">
            <Loader2 class="size-4 animate-spin" aria-hidden="true" /> Opening your browser...
          </p>
          <Button variant="ghost" @click="cancelSignIn()">Cancel</Button>
        </template>
        <template v-else-if="signInPhase.kind === 'waiting'">
          <p class="text-muted-foreground text-sm" role="status">Continue in your browser.</p>
          <Button variant="outline" @click="reopenSignIn()">Open the browser again</Button>
          <Button variant="ghost" @click="cancelSignIn()">Cancel</Button>
        </template>
        <template v-else>
          <Button :variant="wantsAccount ? 'outline' : 'default'" @click="start(false)">
            Sign in with your browser
          </Button>
          <Button :variant="wantsAccount ? 'default' : 'outline'" @click="start(true)">
            Create an account
          </Button>
        </template>
      </CardContent>
    </Card>
  </div>
</template>
