<script setup lang="ts">
// How a printer gets a pairing code — firmware-agnostic wording, shared by the printers page
// (empty state + help) and the pairing page.
</script>

<template>
  <ol class="text-muted-foreground list-decimal space-y-1.5 ps-5 text-sm">
    <li>Load paper and switch the printer on.</li>
    <li>
      The first time, join the Wi-Fi network the printer opens for setup from your phone or
      computer, and give it your Wi-Fi details and this site's address.
    </li>
    <li>
      Once it's online it prints a pairing code and a QR code. Scan the QR code, or open
      <span class="text-foreground font-medium">Pair a printer</span> here and type the code.
    </li>
    <li>
      Codes expire after about 10 minutes. If yours has, restart the printer or wait — it prints a
      fresh one.
    </li>
  </ol>
</template>
