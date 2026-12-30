import { computed } from 'vue'
import { useQuery } from '@tanstack/vue-query'
import { getConfig } from '@/lib/api'

/**
 * The public runtime config (GET /api/config) as a Vue Query read. App.vue mounts it on
 * every page through useMaintenanceMode, so any other component that observes it shares
 * that one cached request rather than making its own. The options are the maintenance
 * check's (uncached, rechecked when the tab becomes visible, no retry, no poll) — they
 * live here so every observer of the key agrees on them.
 *
 * The auth forms read the same endpoint through `publicConfig()` in `@/lib/config` (a
 * promise cache for imperative callers); this is the reactive path.
 */
export function usePublicConfigQuery() {
  return useQuery({
    queryKey: ['public-config'],
    queryFn: getConfig,
    staleTime: Infinity,
    retry: false,
    refetchOnWindowFocus: 'always',
    refetchInterval: false,
  })
}

/**
 * Whether this deployment serves the remote MCP endpoint (`mcp_enabled`). `false` until
 * the config answers, and on a failed or older (field-less) config, so a deployment with
 * MCP off — or one whose answer is not in yet — never advertises it.
 */
export function useMcpEnabled() {
  const query = usePublicConfigQuery()
  return computed(() => query.data.value?.mcp_enabled === true)
}

/**
 * Whether this deployment runs the OAuth authorization server (`oauth_enabled`). Same
 * semantics as `useMcpEnabled`: `false` until the config answers, and on a failed or older
 * (field-less) config. Display-only — the API & apps page's "Connected apps" card uses it
 * to show its loading state early; the grants endpoint (404 when off) stays the source of
 * truth.
 */
export function useOAuthEnabled() {
  const query = usePublicConfigQuery()
  return computed(() => query.data.value?.oauth_enabled === true)
}

/**
 * Whether this deployment serves the thermal-printer routes (`printers_enabled`). Same
 * semantics as `useMcpEnabled`: `false` until the config answers, and on a failed or older
 * (field-less) config — so no printer query fires, and no printer link or print button shows,
 * on a server that would 404 them.
 */
export function usePrintersEnabled() {
  const query = usePublicConfigQuery()
  return computed(() => query.data.value?.printers_enabled === true)
}

/**
 * Whether this deployment serves the life-counter device routes (`life_devices_enabled`). Same
 * semantics as `usePrintersEnabled`: `false` until the config answers, and on a failed or older
 * (field-less) config — so no device query fires and no device link shows, and the life
 * counter's live refresh (which only matters when a device can change a game) stays off.
 */
export function useLifeDevicesEnabled() {
  const query = usePublicConfigQuery()
  return computed(() => query.data.value?.life_devices_enabled === true)
}

/**
 * Whether this deployment serves the card-display routes (`card_displays_enabled`). Same
 * semantics as `usePrintersEnabled`: `false` until the config answers, and on a failed or older
 * (field-less) config — so no display query fires, and no link or "Send to display" button
 * shows, on a server that would 404 them.
 */
export function useCardDisplaysEnabled() {
  const query = usePublicConfigQuery()
  return computed(() => query.data.value?.card_displays_enabled === true)
}

/**
 * Whether this deployment has the print assistant (`print_assistant_enabled`). Same semantics
 * as `usePrintersEnabled`: `false` until the config answers, and on a failed or older
 * (field-less) config — so its button never shows on a server that would 404 it.
 */
export function usePrintAssistantEnabled() {
  const query = usePublicConfigQuery()
  return computed(() => query.data.value?.print_assistant_enabled === true)
}

/** Whether the print assistant also takes a spoken request (`print_assistant_voice_enabled`). */
export function usePrintAssistantVoiceEnabled() {
  const query = usePublicConfigQuery()
  return computed(() => query.data.value?.print_assistant_voice_enabled === true)
}

/**
 * Whether a paired life counter can print by voice here: life-counter devices and the print
 * assistant's voice both on (the server's own rule, `Config::life_voice_print_enabled`; the
 * assistant already needs printers). Decides what the pairing page says a device may do, so it
 * is `false` only where the server has no such routes, or the config is not in yet.
 */
export function useLifeVoicePrintEnabled() {
  const devices = useLifeDevicesEnabled()
  const voice = usePrintAssistantVoiceEnabled()
  return computed(() => devices.value && voice.value)
}
