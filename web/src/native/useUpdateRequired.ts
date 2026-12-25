import { computed, ref } from 'vue'
import { App, type AppInfo } from '@capacitor/app'
import { usePublicConfigQuery } from '@/composables/usePublicConfig'
import { isVersionBelow } from '@/lib/appVersion'

/**
 * Whether the server asks for a newer app (`min_app_version`). False until both versions are
 * known and whenever either can't be read: only a definite answer may block the app.
 */
export function useUpdateRequired() {
  const config = usePublicConfigQuery()
  const info = ref<AppInfo | null>(null)
  App.getInfo().then(
    (value) => (info.value = value),
    () => undefined,
  )
  const updateRequired = computed(
    () =>
      info.value !== null && isVersionBelow(info.value.version, config.data.value?.min_app_version),
  )
  return { updateRequired, info, recheck: () => config.refetch(), checking: config.isFetching }
}
