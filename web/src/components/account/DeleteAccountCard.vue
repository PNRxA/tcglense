<script setup lang="ts">
import { ref } from 'vue'
import { TriangleAlert } from '@lucide/vue'
import DeleteAccountDialog from '@/components/account/DeleteAccountDialog.vue'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'

// The settings page's danger zone. The dialog says what is lost and asks for the password.
const open = ref(false)
</script>

<template>
  <Card class="border-destructive/40">
    <CardHeader>
      <CardTitle class="text-destructive flex items-center gap-2 text-lg">
        <TriangleAlert class="size-5" /> Delete account
      </CardTitle>
      <CardDescription>
        Permanently delete your account and everything in it. This can't be undone.
      </CardDescription>
    </CardHeader>
    <CardContent>
      <Button variant="destructive" type="button" @click="open = true">Delete account…</Button>
    </CardContent>
    <DeleteAccountDialog v-model:open="open" />
  </Card>
</template>
