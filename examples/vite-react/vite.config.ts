import process from 'node:process'

import { resolve } from 'node:path'

import stylex from '@stylexjs/unplugin'
import react from '@vitejs/plugin-react'

import { togi } from '@togi-lang/unplugin'

interface TransformPlugin {
  transform?: ((this: unknown, code: string, id: string, options?: unknown) => unknown)
    | { handler: (this: unknown, code: string, id: string, options?: unknown) => unknown }
}

// `@stylexjs/unplugin` filters by `.js`/`.ts` extensions, so forward compiled
// `.tg`/`.tgx` modules under a `.js` virtual id after `togi.vite()` runs.
const withTogiIds = <T extends TransformPlugin>(plugin: T): T => ({
  ...plugin,
  transform(this: unknown, code: string, id: string, options?: unknown) {
    const handler = typeof plugin.transform === 'function'
      ? plugin.transform
      : plugin.transform?.handler
    if (!handler)
      return null
    const targetId = /\.tgx?$/.test(id) ? `${id}.js` : id
    return handler.call(this, code, targetId, options)
  },
})

export default {
  plugins: [
    togi.vite({ togiBin: process.env.TOGI_BIN ?? resolve(import.meta.dirname, '../../target/debug/togi') }),
    withTogiIds(stylex.vite({ useCSSLayers: true })),
    react(),
  ],
}
