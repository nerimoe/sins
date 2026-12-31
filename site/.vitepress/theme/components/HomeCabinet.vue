<script setup lang="ts">
// A drawing of the page that sins serves while a game runs: the cabinet with its lights and who
// presses what. Not a screenshot, so it says nothing that a version of sins may change.
const air = [false, false, true, true, false, false]
const cells = [0, 0, 0, 1, 1, 0, 2, 2, 2, 0, 1, 1, 0, 0, 0, 0]
const held = [
  { control: 'chusan.slider.7.up', by: '键盘', key: 'G' },
  { control: 'chusan.slider.9.up', by: '键盘', key: 'H' },
  { control: 'nfc.scan', by: '键盘', key: 'Enter' },
]
const devices = ['io4', 'nfc', 'slider', 'led_left', 'led_right']
</script>

<template>
  <figure class="cabinet" role="img" aria-label="sins 的网页界面示意：机台的灯光、当前按下的按键和设备">
    <div class="bar" aria-hidden="true">
      <span class="dots"><i /><i /><i /></span>
      <span class="address">127.0.0.1:48080</span>
    </div>
    <div class="tabs" aria-hidden="true">
      <span class="on">仪表板</span><span>插件</span><span>按键</span><span>补丁</span>
    </div>
    <div class="panel" aria-hidden="true">
      <div class="air">
        <i v-for="(on, n) in air" :key="n" :class="{ on }" />
      </div>
      <div class="slider">
        <i v-for="(level, n) in cells" :key="n" :class="`level-${level}`" />
      </div>
      <ul class="held">
        <li v-for="one in held" :key="one.control">
          <code>{{ one.control }}</code>
          <span>{{ one.by }}</span>
          <kbd>{{ one.key }}</kbd>
        </li>
      </ul>
      <div class="devices">
        <span v-for="device in devices" :key="device">{{ device }}</span>
      </div>
    </div>
  </figure>
</template>

<style scoped>
.cabinet {
  inline-size: min(100%, 30rem);
  margin: 0 auto;
  border: 1px solid var(--vp-c-divider);
  border-radius: 16px;
  background: var(--vp-c-bg-soft);
  box-shadow: var(--vp-shadow-3);
  overflow: hidden;
  font-size: 0.8125rem;
  text-align: start;
}
.bar {
  display: flex;
  align-items: center;
  gap: 0.75rem;
  padding: 0.625rem 0.875rem;
  border-block-end: 1px solid var(--vp-c-divider);
}
.dots {
  display: flex;
  gap: 0.375rem;
}
.dots i {
  inline-size: 0.625rem;
  block-size: 0.625rem;
  border-radius: 50%;
  background: var(--vp-c-default-3);
}
.address {
  flex: 1;
  padding: 0.125rem 0.75rem;
  border-radius: 999px;
  background: var(--vp-c-bg);
  color: var(--vp-c-text-2);
  font-family: var(--vp-font-family-mono);
}
.tabs {
  display: flex;
  gap: 0.25rem;
  padding: 0.5rem 0.875rem 0;
}
.tabs span {
  padding: 0.25rem 0.875rem;
  border-radius: 999px;
  color: var(--vp-c-text-2);
}
.tabs .on {
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-brand-1);
  font-weight: 600;
}
.panel {
  display: grid;
  gap: 0.875rem;
  padding: 1rem 0.875rem 0.875rem;
}
.air {
  display: grid;
  grid-template-columns: repeat(6, 1fr);
  gap: 0.375rem;
}
.air i {
  block-size: 0.375rem;
  border-radius: 999px;
  background: var(--vp-c-default-3);
}
.air .on {
  background: var(--vp-c-brand-1);
}
.slider {
  display: grid;
  grid-template-columns: repeat(16, 1fr);
  gap: 0.1875rem;
  padding: 0.375rem;
  border-radius: 12px;
  background: var(--vp-c-bg);
}
.slider i {
  aspect-ratio: 1 / 2.4;
  border-radius: 4px;
  background: var(--vp-c-default-soft);
}
.slider .level-1 {
  background: var(--sins-light-1);
}
.slider .level-2 {
  background: var(--sins-light-2);
}
.held {
  display: grid;
  gap: 0.25rem;
  margin: 0;
  padding: 0;
  list-style: none;
}
.held li {
  display: grid;
  grid-template-columns: 1fr auto auto;
  align-items: center;
  gap: 0.625rem;
  padding: 0.3125rem 0.625rem;
  border-radius: 8px;
  background: var(--vp-c-bg);
  color: var(--vp-c-text-2);
}
.held code {
  color: var(--vp-c-text-1);
  font-size: 0.75rem;
  background: none;
  padding: 0;
}
.held kbd {
  min-inline-size: 1.75rem;
  padding: 0 0.375rem;
  border: 1px solid var(--vp-c-divider);
  border-radius: 6px;
  font-family: var(--vp-font-family-mono);
  font-size: 0.75rem;
  text-align: center;
}
.devices {
  display: flex;
  flex-wrap: wrap;
  gap: 0.375rem;
}
.devices span {
  padding: 0.0625rem 0.625rem;
  border-radius: 999px;
  background: var(--sins-ok-bg);
  color: var(--sins-ok);
  font-family: var(--vp-font-family-mono);
  font-size: 0.75rem;
}
@media (prefers-reduced-motion: no-preference) {
  .slider .level-2 {
    animation: touch 2.4s ease-in-out infinite;
  }
}
@keyframes touch {
  50% {
    opacity: 0.55;
  }
}
</style>
