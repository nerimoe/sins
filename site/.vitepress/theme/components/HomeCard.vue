<script setup lang="ts">
defineProps<{ title: string }>()
</script>

<template>
  <article class="home-card">
    <h3>{{ title }}</h3>
    <div class="body"><slot /></div>
  </article>
</template>

<style scoped>
.home-card {
  display: grid;
  grid-template-rows: auto 1fr;
  gap: 0.5rem;
  padding: 1.25rem 1.25rem 1rem;
  border: 1px solid var(--vp-c-divider);
  border-radius: 16px;
  background: var(--vp-c-bg-soft);
  min-inline-size: 0;
}
h3 {
  margin: 0;
  font-size: 1.0625rem;
  line-height: 1.5;
}
.body {
  display: grid;
  grid-template-rows: auto 1fr;
  align-content: start;
  min-inline-size: 0;
  color: var(--vp-c-text-2);
  font-size: 0.9375rem;
}
.body :deep(p) {
  margin: 0 0 0.75rem;
  line-height: 1.7;
}
.body :deep(div[class*='language-']) {
  align-self: end;
  margin: 0;
  border-radius: 10px;
  background: var(--vp-c-bg);
}
.body :deep(pre) {
  padding-block: 0.875rem;
}
</style>
