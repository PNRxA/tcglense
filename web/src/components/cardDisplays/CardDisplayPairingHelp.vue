<script setup lang="ts">
// How a card display gets a pairing code — firmware-agnostic wording, shared by the displays
// page (empty state + help) and the pairing page.
</script>

<template>
  <ol class="text-muted-foreground list-decimal space-y-1.5 ps-5 text-sm">
    <li>Switch the display on.</li>
    <li>
      The first time, join the Wi-Fi network it opens for setup from your phone or computer, and
      give it your Wi-Fi details and this site's address.
    </li>
    <li>
      Once it's online it shows a pairing code and a QR code. Scan the QR code, or open
      <span class="text-foreground font-medium">Pair a card display</span> here and type the code.
    </li>
    <li>
      Codes expire after about 10 minutes. If yours has, wake or restart the display for a fresh
      one.
    </li>
  </ol>
</template>
