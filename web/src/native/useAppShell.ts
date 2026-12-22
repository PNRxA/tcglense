import { watch } from 'vue'
import { App } from '@capacitor/app'
import { SystemBars, SystemBarsStyle } from '@capacitor/core'
import { useRouter } from 'vue-router'
import { useAuthStore } from '@/stores/auth'
import { useThemeStore } from '@/stores/theme'
import { installBackButton } from './backButton'
import { installLinkHandling } from './links'
import { handleAppUrl } from './signIn'

/** Connect the page to the device, once, from the app's root component. */
export function useAppShell(): void {
  const router = useRouter()
  const auth = useAuthStore()
  const theme = useThemeStore()

  installLinkHandling(router)
  installBackButton(router)

  // The callback, whether the app was waiting for it or is started by it.
  void App.addListener('appUrlOpen', ({ url }) => void handleAppUrl(url, router))
  App.getLaunchUrl().then(
    (launch) => {
      if (launch?.url) void handleAppUrl(launch.url, router)
    },
    () => undefined,
  )

  // The app's own theme can differ from the phone's, so the clock's color follows the app.
  watch(
    () => theme.resolvedTheme,
    (value) =>
      void SystemBars.setStyle({
        style: value === 'dark' ? SystemBarsStyle.Dark : SystemBarsStyle.Light,
      }).catch(() => undefined),
    { immediate: true },
  )

  // A phone often starts the app offline: pick the kept session up when it can be.
  const retryRestore = () => {
    if (document.hidden || auth.isAuthenticated || !auth.restoreRecoverable) return
    void auth.tryRestore()
  }
  window.addEventListener('online', retryRestore)
  document.addEventListener('visibilitychange', retryRestore)
}
