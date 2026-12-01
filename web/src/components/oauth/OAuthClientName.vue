<script setup lang="ts">
// The app's self-reported name as the subject of a sentence on the consent page — shared by
// the consent card and the client-error card (views/OAuthAuthorizeView.vue). The name is
// untrusted text: interpolated, labelled as unverified, and wrapped in `<bdi>` so a name
// carrying direction overrides can't reorder the label beside it (the server strips those
// characters too; this is defence in depth).

defineProps<{ name: string | null }>()
</script>

<template>
  <template v-if="name">
    <strong class="text-foreground"
      >“<bdi>{{ name }}</bdi
      >”</strong
    >
    <span> (name provided by the app, not verified)</span>
  </template>
  <template v-else>An app that didn't give its name</template>
</template>
