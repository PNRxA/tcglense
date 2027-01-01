<script setup lang="ts">
import { ref, toRef } from 'vue'
import { ArrowDownUp, Download, FileDown } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import ImportCollectionDialog from '@/components/collection/ImportCollectionDialog.vue'
import { ApiError, type CollectionExportFormat, exportCollectionCsv } from '@/lib/api'
import { downloadBlob } from '@/lib/download'
import { useAuthStore } from '@/stores/auth'

// The import / export surface for the per-game collection landing: the import dialog and
// a provider-shaped CSV export. Keyed only off the game; mounted by GameCollectionView
// when the visitor is signed in.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')

// Export the collection to a provider-shaped CSV (Archidekt or Moxfield). The download
// needs the access token, so it goes through the auth store's authFetch (which refreshes
// once on a 401) rather than a plain link; the blob is then saved client-side.
const auth = useAuthStore()
const importOpen = ref(false)
const exporting = ref(false)
const exportMessage = ref<string | null>(null)
async function exportCollection(format: CollectionExportFormat) {
  if (exporting.value) return
  exporting.value = true
  exportMessage.value = null
  try {
    const blob = await auth.authFetch((token) => exportCollectionCsv(token, game.value, format))
    await downloadBlob(blob, `tcglense-${game.value}-collection-${format}.csv`)
  } catch (err) {
    exportMessage.value = err instanceof ApiError ? err.message : 'Export failed. Please try again.'
  } finally {
    exporting.value = false
  }
}
</script>

<template>
  <!-- One dialog, two ways to it: a button beside Export where there is room, one shared menu on a
       phone. -->
  <div class="contents">
    <Button variant="outline" class="max-md:hidden" @click="importOpen = true">
      <Download />
      Import
    </Button>
    <DropdownMenu>
      <DropdownMenuTrigger as-child>
        <Button
          variant="outline"
          class="max-md:size-11 max-md:px-0 max-md:has-[>svg]:px-0"
          :disabled="exporting"
        >
          <FileDown class="max-md:hidden" />
          <ArrowDownUp class="md:hidden" />
          <span class="max-md:hidden">Export</span>
          <span class="sr-only md:hidden">Import or export</span>
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" class="w-56">
        <DropdownMenuItem class="md:hidden" @select="importOpen = true">
          <Download />
          Import a collection
        </DropdownMenuItem>
        <DropdownMenuSeparator class="md:hidden" />
        <DropdownMenuLabel>Export collection</DropdownMenuLabel>
        <DropdownMenuItem @select="exportCollection('archidekt')">
          <FileDown />
          Archidekt CSV
        </DropdownMenuItem>
        <DropdownMenuItem @select="exportCollection('moxfield')">
          <FileDown />
          Moxfield CSV
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
    <p v-if="exportMessage" class="text-destructive order-last basis-full text-sm" role="status">
      {{ exportMessage }}
    </p>
    <ImportCollectionDialog v-model:open="importOpen" :game="game" />
  </div>
</template>
