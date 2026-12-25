import { computed, ref } from 'vue'
import { defineStore } from 'pinia'

// Whether a page has taken the whole viewport (a life game in focus mode). While one has, App.vue
// takes the top bar, sidebar, footer and tab bar out of the document rather than letting the page
// cover them, so nothing focusable or scrollable is left underneath. Counted, so one page leaving
// as another arrives can't release the other's claim. Claim it through `useFullViewport`.
export const useShellStore = defineStore('shell', () => {
  const claims = ref(0)
  const fullViewport = computed(() => claims.value > 0)

  function claim() {
    claims.value++
  }
  function release() {
    claims.value--
  }

  return { fullViewport, claim, release }
})
