<script setup lang="ts">
import { computed, ref } from 'vue'
import { X } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import PrintJobStatusChip from '@/components/printers/PrintJobStatusChip.vue'
import { useCancelPrintJobMutation, usePrintJobsQuery } from '@/composables/printerQueries'
import { timeAgo } from '@/lib/devices'
import { cancelErrorMessage } from '@/lib/printers'

// One printer's recent jobs (newest first, ≤ 50 from the API; the first few shown, the rest
// behind "Show all"), each with its status chip and — while still queued — a cancel button.
// Polls quickly while a job is in flight (see `usePrintJobsQuery`).
const props = defineProps<{ printerId: number }>()

const COLLAPSED = 5

const jobsQuery = usePrintJobsQuery(() => props.printerId)
const cancel = useCancelPrintJobMutation()
const cancelError = ref<string | null>(null)
const showAll = ref(false)

const jobs = computed(() => jobsQuery.data.value?.jobs ?? [])
const visible = computed(() => (showAll.value ? jobs.value : jobs.value.slice(0, COLLAPSED)))

async function onCancel(jobId: number) {
  cancelError.value = null
  try {
    await cancel.mutateAsync({ printerId: props.printerId, jobId })
  } catch (err) {
    cancelError.value = cancelErrorMessage(err)
  }
}
</script>

<template>
  <div>
    <h3 class="text-muted-foreground mb-2 text-xs font-medium tracking-wide uppercase">
      Recent jobs
    </h3>
    <p v-if="jobsQuery.isPending.value" class="text-muted-foreground text-sm">Loading…</p>
    <p v-else-if="jobsQuery.isLoadingError.value" class="text-destructive text-sm">
      Couldn't load this printer's jobs.
    </p>
    <p v-else-if="jobs.length === 0" class="text-muted-foreground text-sm">
      Nothing printed yet. Print a tabletop slip above, or use the Print button on any card page.
    </p>
    <ul v-else class="divide-border divide-y">
      <li v-for="job in visible" :key="job.id" class="flex items-center gap-3 py-2 text-sm">
        <div class="min-w-0 flex-1">
          <p class="truncate font-medium">
            {{ job.title }}
            <span v-if="job.copies > 1" class="text-muted-foreground font-normal">
              × {{ job.copies }}
            </span>
          </p>
          <p class="text-muted-foreground truncate text-xs">
            {{ timeAgo(job.created_at) }}
            <template v-if="job.detail"> · {{ job.detail }}</template>
          </p>
        </div>
        <PrintJobStatusChip :status="job.status" />
        <Button
          v-if="job.status === 'queued'"
          variant="ghost"
          size="sm"
          type="button"
          class="text-muted-foreground hover:text-destructive"
          :disabled="cancel.isPending.value"
          @click="onCancel(job.id)"
        >
          <X class="size-4" /> Cancel
        </Button>
      </li>
    </ul>
    <p v-if="cancelError" class="text-destructive mt-1 text-sm" role="alert">{{ cancelError }}</p>
    <Button
      v-if="jobs.length > COLLAPSED"
      variant="link"
      size="sm"
      type="button"
      class="px-0"
      @click="showAll = !showAll"
    >
      {{ showAll ? 'Show fewer' : `Show all ${jobs.length}` }}
    </Button>
  </div>
</template>
