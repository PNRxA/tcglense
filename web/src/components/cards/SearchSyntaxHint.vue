<!--
  Help shown under the catalog search boxes. The backend understands a
  Scryfall-style query grammar (see api/src/scryfall/search/); this nudges users
  toward it, and the adjacent AdvancedSearchPanel ("Filters") assembles the same
  syntax point-and-click. Unsupported operators come back as a clear error message.
-->
<template>
  <!-- flex-wrap: the compiler drops the whitespace between these, which left no place to break. -->
  <p class="text-muted-foreground flex flex-wrap items-center gap-1 text-xs">
    <span>Scryfall-style search —</span>
    <code class="bg-muted whitespace-nowrap rounded px-1 py-0.5">t:goblin c:r</code>
    <code class="bg-muted whitespace-nowrap rounded px-1 py-0.5">mv&lt;=2</code>
    <code class="bg-muted whitespace-nowrap rounded px-1 py-0.5">o:flying r&gt;=rare</code>
    <code class="bg-muted whitespace-nowrap rounded px-1 py-0.5">otag:ramp</code>
    <code class="bg-muted whitespace-nowrap rounded px-1 py-0.5">art:squirrel</code>
    <a
      href="https://scryfall.com/docs/syntax"
      target="_blank"
      rel="noopener noreferrer"
      class="hover:text-foreground whitespace-nowrap underline"
    >
      syntax guide
    </a>
  </p>
</template>
