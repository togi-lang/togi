import path from 'node:path'

import { existsSync, readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

import { describe, expect, it } from 'vitest'

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')

interface GrammarContribution {
  path: string
  scopeName: string
}

interface LanguageContribution {
  configuration?: string
  extensions?: string[]
  id: string
}

interface Manifest {
  capabilities?: {
    untrustedWorkspaces?: { description?: string, supported: 'limited' | boolean }
  }
  contributes: {
    configuration: {
      properties: Record<string, { scope?: string }>
    }
    grammars: GrammarContribution[]
    languages: LanguageContribution[]
  }
}

const manifest = JSON.parse(readFileSync(path.join(root, 'package.json'), 'utf8')) as Manifest

describe('extension manifest', () => {
  it('contributes both languages with existing grammar and configuration', () => {
    expect(manifest.contributes.languages.map(language => language.id)).toEqual([
      'togi',
      'togi-x',
    ])
    for (const grammar of manifest.contributes.grammars) {
      const grammarPath = path.join(root, grammar.path)
      expect(existsSync(grammarPath), grammar.path).toBe(true)
      const parsed = JSON.parse(readFileSync(grammarPath, 'utf8')) as { scopeName: string }
      expect(parsed.scopeName).toBe(grammar.scopeName)
      expect(parsed.scopeName.length).toBeGreaterThan(0)
    }
    for (const language of manifest.contributes.languages) {
      expect(existsSync(path.join(root, language.configuration ?? '')), language.id).toBe(true)
    }
  })

  it('registers .tg and .tgx extensions', () => {
    const extensions = manifest.contributes.languages.flatMap(language => language.extensions ?? [])
    expect(extensions).toEqual(['.tg', '.tgx'])
  })

  it('keeps the program it runs out of a workspace\'s hands', () => {
    // `togi.sumu.path` names a program the extension executes. With the
    // default (window) scope a repository's own `.vscode/settings.json`
    // could set it; machine scope leaves it to user and remote settings.
    expect(manifest.contributes.configuration.properties['togi.sumu.path']?.scope).toBe('machine')
    // Stated outright rather than left to the default for extensions
    // that say nothing: no language server in Restricted Mode.
    expect(manifest.capabilities?.untrustedWorkspaces?.supported).toBe(false)
    expect(manifest.capabilities?.untrustedWorkspaces?.description).toBeTruthy()
  })
})
