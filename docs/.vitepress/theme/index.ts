import type { Theme } from 'vitepress'

import TwoslashFloatingVue from '@shikijs/vitepress-twoslash/client'
import DefaultTheme from 'vitepress/theme'

import '@shikijs/vitepress-twoslash/style.css'

export default {
  enhanceApp: ({ app }) => {
    app.use(TwoslashFloatingVue)
  },
  extends: DefaultTheme,
} satisfies Theme
