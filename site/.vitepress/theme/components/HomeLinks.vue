<script setup lang="ts">
import { withBase } from 'vitepress'

const repo = 'https://github.com/nerimoe/sins'
const links = [
  { text: '下载', about: 'GitHub 上的最新版本', href: `${repo}/releases/latest` },
  { text: '使用说明', about: '从放进游戏目录开始', href: withBase('/guide/') },
  { text: '示例插件', about: '手柄、灯带、网络刷卡', href: `${repo}/tree/main/examples` },
  { text: 'GitHub', about: '源代码与问题反馈', href: repo },
]
</script>

<template>
  <ul class="home-links">
    <li v-for="link in links" :key="link.text">
      <a :href="link.href" class="no-icon">
        <strong>{{ link.text }}</strong>
        <span>{{ link.about }}</span>
      </a>
    </li>
  </ul>
</template>

<style scoped>
.home-links {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(100%, 13rem), 1fr));
  gap: 0.75rem;
  margin: 0;
  padding: 0;
  list-style: none;
}
.home-links li {
  margin: 0;
}
a {
  display: grid;
  gap: 0.125rem;
  block-size: 100%;
  padding: 0.875rem 1.125rem;
  border: 1px solid var(--vp-c-divider);
  border-radius: 14px;
  color: inherit;
  text-decoration: none;
  transition: border-color 0.15s, background-color 0.15s;
}
a:hover,
a:focus-visible {
  border-color: var(--vp-c-brand-1);
  background: var(--vp-c-brand-soft);
}
strong {
  color: var(--vp-c-text-1);
}
span {
  color: var(--vp-c-text-2);
  font-size: 0.875rem;
}
</style>
