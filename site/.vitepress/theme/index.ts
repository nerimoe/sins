import { h } from 'vue'
import type { Theme } from 'vitepress'
import DefaultTheme from 'vitepress/theme'

import HomeCabinet from './components/HomeCabinet.vue'
import HomeCard from './components/HomeCard.vue'
import HomeLinks from './components/HomeLinks.vue'
import './style.css'

export default {
  extends: DefaultTheme,
  // Next to the words of the home page: what sins shows of the cabinet while a game runs.
  Layout: () => h(DefaultTheme.Layout, null, { 'home-hero-image': () => h(HomeCabinet) }),
  enhanceApp({ app }) {
    app.component('HomeCard', HomeCard)
    app.component('HomeLinks', HomeLinks)
  },
} satisfies Theme
