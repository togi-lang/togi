import react from '@vitejs/plugin-react'
import stylex from '@stylexjs/unplugin'
import { togi } from '@togi-lang/unplugin'
import { resolve } from 'node:path'
import { defineConfig } from 'vite'

export default defineConfig({
  plugins: [
    togi.vite({ togiBin: process.env.TOGI_BIN ?? resolve(import.meta.dirname, '../../target/debug/togi') }),
    stylex.vite({ useCSSLayers: true }),
    react(),
  ],
})
