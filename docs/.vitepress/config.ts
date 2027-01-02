import type { MarkdownOptions, MarkdownRenderer } from 'vitepress'

import { resolve } from 'node:path'

import { transformerTogiTwoslash } from '@togi-lang/twoslash'
import { defineConfig } from 'vitepress'

import togiXGrammar from '../../packages/vscode/syntaxes/togi-x.tmLanguage.json' with { type: 'json' }
import togiGrammar from '../../packages/vscode/syntaxes/togi.tmLanguage.json' with { type: 'json' }

const languages = [
  { ...togiGrammar, aliases: ['tg'], name: 'togi' },
  { ...togiXGrammar, aliases: ['togi-x'], name: 'tgx' },
] satisfies NonNullable<MarkdownOptions['languages']>

// Vue treats `{{` in inline code as interpolation, and the error reference quotes it.
const escapeInterpolation = (md: MarkdownRenderer) => {
  const renderCodeInline = md.renderer.rules.code_inline
    ?? ((tokens, idx) => `<code>${md.utils.escapeHtml(tokens[idx].content)}</code>`)
  md.renderer.rules.code_inline = (tokens, idx, options, env, self) =>
    renderCodeInline(tokens, idx, options, env, self).replaceAll('{{', '&#123;&#123;')
}

export default defineConfig({
  cleanUrls: true,
  description: 'A statically typed language that compiles to JavaScript and TypeScript declarations.',
  markdown: {
    codeTransformers: [
      transformerTogiTwoslash({
        cacheDir: resolve(import.meta.dirname, 'cache/twoslash'),
      }),
    ],
    config: escapeInterpolation,
    languages,
  },
  srcExclude: ['adr/**', 'agents/**', 'audit/**', 'research/**', 'out/**'],
  themeConfig: {
    editLink: {
      pattern: 'https://github.com/togi-lang/togi/edit/main/docs/:path',
      text: 'Edit this page on GitHub',
    },
    nav: [
      {
        items: [
          { link: '/introduction', text: 'Introduction' },
          { link: '/getting-started', text: 'Getting started' },
          { link: '/cheatsheet', text: 'Cheatsheet' },
        ],
        text: 'Guide',
      },
      {
        items: [
          { link: '/syntax', text: 'Syntax' },
          { link: '/tooling', text: 'Tooling & CLI' },
          { link: '/errors', text: 'Error codes' },
        ],
        text: 'Reference',
      },
    ],
    search: { provider: 'local' },
    sidebar: [
      {
        items: [
          { link: '/introduction', text: 'Introduction' },
          { link: '/getting-started', text: 'Getting started' },
          { link: '/cheatsheet', text: 'TypeScript to togi cheatsheet' },
        ],
        text: 'Overview',
      },
      {
        items: [
          { link: '/syntax', text: 'Syntax reference' },
          { link: '/tooling', text: 'Tooling & CLI' },
          { link: '/errors', text: 'Error reference' },
        ],
        text: 'Reference',
      },
    ],
    socialLinks: [
      { icon: 'github', link: 'https://github.com/togi-lang/togi' },
    ],
  },
  title: 'togi',
})
