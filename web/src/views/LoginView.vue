<script setup lang="ts">
import { computed, ref } from 'vue'
import { Loader2 } from '@lucide/vue'
import { RouterLink, useRoute } from 'vue-router'
import { Button } from '@/components/ui/button'
import {
  Card,
  CardContent,
  CardDescription,
  CardFooter,
  CardHeader,
  CardTitle,
} from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { useAuthSubmit } from '@/composables/useAuthSubmit'
import { useTurnstile } from '@/composables/useTurnstile'
import { ApiError, resendVerification } from '@/lib/api'
import { usePageMeta } from '@/lib/seo'
import { REDIRECT_DROPPED_QUERY, safeInternalPath } from '@/lib/utils'
import { useAuthStore } from '@/stores/auth'

const auth = useAuthStore()
const route = useRoute()
const { error, errorStatus, loading, submit } = useAuthSubmit()
const redirect = computed(() => safeInternalPath(route.query.redirect))
// The page that sent the user here had a link too long to carry through sign-in
// (`loginRedirectQuery`) — say so rather than silently dropping them on `/` afterwards.
const redirectDropped = computed(() => route.query[REDIRECT_DROPPED_QUERY] === '1')
const registerTo = computed(() => ({
  path: '/register',
  ...(redirect.value ? { query: { redirect: redirect.value } } : {}),
}))

usePageMeta({ title: 'Sign in', canonicalPath: '/login', noindex: true })

const email = ref('')
const password = ref('')
const turnstileEl = ref<HTMLElement>()
const { execute } = useTurnstile(turnstileEl)

function onSubmit() {
  submit(async () => {
    const captcha_token = (await execute()) ?? undefined
    await auth.login({ email: email.value, password: password.value, captcha_token })
  })
}

// A 403 means the credentials were right but the email is unverified — offer to
// resend the verification link (the server answers generically either way).
const resendLoading = ref(false)
const resendSent = ref(false)
const resendError = ref<string | null>(null)

async function onResend() {
  resendSent.value = false
  resendError.value = null
  resendLoading.value = true
  try {
    const captcha_token = (await execute()) ?? undefined
    await resendVerification({ email: email.value, captcha_token })
    resendSent.value = true
  } catch (err) {
    resendError.value =
      err instanceof ApiError ? err.message : 'Something went wrong. Please try again.'
  } finally {
    resendLoading.value = false
  }
}
</script>

<template>
  <div
    class="flex min-h-[calc(100vh-3.5rem-var(--app-bottom-offset))] items-center justify-center px-4 py-12"
  >
    <Card class="w-full max-w-sm">
      <CardHeader>
        <CardTitle class="text-2xl">Welcome back</CardTitle>
        <CardDescription>Sign in to your TCGLense account</CardDescription>
      </CardHeader>
      <CardContent>
        <p
          v-if="redirectDropped"
          class="bg-warning/15 text-warning mb-4 rounded-md px-3 py-2 text-sm"
          role="status"
        >
          The page you were opening had a link too long to return to after signing in. Once you're
          signed in, start again from where you came from (for example, reconnect the app).
        </p>
        <form
          class="flex flex-col gap-4"
          :aria-busy="loading || resendLoading || undefined"
          @submit.prevent="onSubmit"
        >
          <div class="flex flex-col gap-2">
            <Label for="email">Email</Label>
            <Input
              id="email"
              v-model="email"
              name="email"
              type="email"
              autocomplete="email"
              maxlength="254"
              placeholder="you@example.com"
              required
              :aria-invalid="Boolean(error) || undefined"
              :aria-describedby="error ? 'login-error' : undefined"
            />
          </div>
          <div class="grid grid-cols-[1fr_auto] items-center gap-x-2 gap-y-2">
            <Label for="password" class="col-start-1 row-start-1">Password</Label>
            <Input
              id="password"
              v-model="password"
              class="col-span-2 row-start-2"
              name="password"
              type="password"
              autocomplete="current-password"
              maxlength="1024"
              required
              :aria-invalid="Boolean(error) || undefined"
              :aria-describedby="error ? 'login-error' : undefined"
            />
            <RouterLink
              to="/forgot-password"
              class="text-muted-foreground col-start-2 row-start-1 text-xs hover:underline"
            >
              Forgot password?
            </RouterLink>
          </div>
          <p v-if="error" id="login-error" class="text-destructive text-sm" role="alert">
            {{ error }}
          </p>
          <p v-if="errorStatus === 403" class="text-muted-foreground text-sm">
            Check your inbox for the verification link, or
            <button
              type="button"
              class="text-primary font-medium hover:underline disabled:opacity-50"
              :disabled="resendLoading || loading"
              @click="onResend"
            >
              {{ resendLoading ? 'requesting another...' : 'request another' }}</button
            >.
          </p>
          <p v-if="resendSent" class="text-muted-foreground text-sm" role="status">
            If this account still needs verification, another link will arrive soon.
          </p>
          <p v-if="resendError" class="text-destructive text-sm" role="alert">
            {{ resendError }}
          </p>
          <div ref="turnstileEl" class="empty:hidden"></div>
          <Button type="submit" class="w-full" :disabled="loading || resendLoading">
            <Loader2 v-if="loading" class="animate-spin" />
            {{ loading ? 'Signing in...' : 'Sign in' }}
          </Button>
        </form>
      </CardContent>
      <CardFooter class="justify-center">
        <p class="text-muted-foreground text-sm">
          Don't have an account?
          <RouterLink :to="registerTo" class="text-primary font-medium hover:underline">
            Create one
          </RouterLink>
        </p>
      </CardFooter>
    </Card>
  </div>
</template>
