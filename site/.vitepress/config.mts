import { defineConfig } from 'vitepress'

const repo = 'https://github.com/nerimoe/sins'
// The QQ group 1137823647.
const group = 'https://qm.qq.com/q/7lg30Bg9Vu'

// What a player reads, from the first start on.
const guide = [
  {
    text: '入门',
    items: [
      { text: '为什么用 sins', link: '/guide/why' },
      { text: '与 Mod 和其他工具的区别', link: '/guide/compare' },
      { text: '开始使用', link: '/guide/' },
      { text: '从 segatools 迁移', link: '/guide/from-segatools' },
      { text: '支持的游戏', link: '/games' },
    ],
  },
  {
    text: '设置',
    items: [
      { text: '配置文件与设置页', link: '/guide/settings' },
      { text: '按键、刷卡与设备', link: '/guide/devices' },
      { text: '联网', link: '/guide/network' },
    ],
  },
  {
    text: '扩展',
    items: [
      { text: '插件', link: '/guide/plugins' },
      { text: '补丁与带壳程序', link: '/guide/patches' },
    ],
  },
  {
    text: '排查问题',
    items: [
      { text: '常见问题', link: '/guide/faq' },
      { text: '日志', link: '/guide/logs' },
    ],
  },
]

export default defineConfig({
  lang: 'zh-CN',
  title: 'sins',
  description: '在普通 Windows 电脑上运行街机游戏：一个 sins.exe 适用于所有游戏，功能全部由插件提供。',
  cleanUrls: true,
  sitemap: { hostname: 'https://sins.neri.moe' },
  // `zh/` is the site: another language gets a folder of its own, served under its name.
  rewrites: { 'zh/:rest*': ':rest*' },
  head: [['link', { rel: 'icon', type: 'image/svg+xml', href: '/logo.svg' }]],
  themeConfig: {
    logo: '/logo.svg',
    nav: [
      { text: '使用', link: '/guide/', activeMatch: '^/guide/' },
      { text: '支持的游戏', link: '/games' },
      { text: '开发', link: '/dev/', activeMatch: '^/dev/' },
      { text: '更新日志', link: `${repo}/releases` },
    ],
    sidebar: {
      '/guide/': guide,
      '/games': guide,
      '/dev/': [
        {
          text: '开发',
          items: [
            { text: '编写插件', link: '/dev/' },
            { text: '完整的插件手册', link: `${repo}/blob/main/docs/plugins.md` },
            { text: '架构', link: `${repo}/blob/main/docs/ARCHITECTURE.md` },
            { text: '示例插件', link: `${repo}/tree/main/examples` },
          ],
        },
      ],
    },
    socialLinks: [
      { icon: 'qq', link: group, ariaLabel: 'QQ 交流群' },
      { icon: 'github', link: repo },
    ],
    search: {
      provider: 'local',
      options: {
        translations: {
          button: { buttonText: '搜索', buttonAriaLabel: '搜索' },
          modal: {
            noResultsText: '没有找到',
            resetButtonTitle: '清除',
            footer: { selectText: '选择', navigateText: '切换', closeText: '关闭' },
          },
        },
      },
    },
    outline: { label: '本页内容', level: [2, 3] },
    docFooter: { prev: '上一页', next: '下一页' },
    darkModeSwitchLabel: '外观',
    lightModeSwitchTitle: '切换到浅色',
    darkModeSwitchTitle: '切换到深色',
    sidebarMenuLabel: '目录',
    returnToTopLabel: '回到顶部',
    externalLinkIcon: true,
  },
})
