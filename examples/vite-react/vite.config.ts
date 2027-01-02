import process from 'node:process'

import { resolve } from 'node:path'

import stylex from '@stylexjs/unplugin'
import react from '@vitejs/plugin-react'

import { togi } from '@togi-lang/unplugin'
import { defineConfig } from 'vite'

export default defineConfig({
  plugins: [
    togi.vite({ togiBin: process.env.TOGI_BIN ?? resolve(import.meta.dirname, '../../target/debug/togi') }),
    stylex.vite({ useCSSLayers: true }),
    react(),
  ],
})
