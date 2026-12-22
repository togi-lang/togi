import type { DocumentSelector, LanguageClientOptions, ServerOptions } from 'vscode-languageclient/node'

import { LanguageClient, TransportKind } from 'vscode-languageclient/node'

import * as vscode from 'vscode'

import { resolveServerCommand, resolveSumuPath, shellQuote } from './serverOptions'

const documentSelector: DocumentSelector = [
  { language: 'togi', scheme: 'file' },
  { language: 'togi-x', scheme: 'file' },
]

const configuredSumuPath = (): string =>
  vscode.workspace.getConfiguration('togi').get<string>('sumu.path', '')

const workspaceFolder = (): string | undefined =>
  vscode.workspace.workspaceFolders?.[0]?.uri.fsPath

const runSumuSubcommand = (subcommand: string): void => {
  const folder = workspaceFolder()
  const binary = resolveSumuPath({ configuredPath: configuredSumuPath() })
  const terminal = vscode.window.createTerminal({ cwd: folder, name: 'togi' })
  terminal.show()
  terminal.sendText(`${shellQuote(binary)} ${subcommand}`)
}

interface Extension {
  activate: (context: vscode.ExtensionContext) => void
  deactivate: () => Promise<void> | undefined
}

const createExtension = (): Extension => {
  let client: LanguageClient | undefined
  return {
    activate: (context) => {
      const { args, command } = resolveServerCommand({ configuredPath: configuredSumuPath() })
      const serverOptions: ServerOptions = { args, command, transport: TransportKind.stdio }
      const clientOptions: LanguageClientOptions = {
        documentSelector,
        synchronize: {},
      }
      client = new LanguageClient('togi', 'Togi', serverOptions, clientOptions)
      void client.start()
      context.subscriptions.push(
        vscode.commands.registerCommand('togi.build', () => runSumuSubcommand('build')),
        vscode.commands.registerCommand('togi.check', () => runSumuSubcommand('check')),
      )
    },
    deactivate: async () => client?.stop(),
  }
}

const extension = createExtension()

export const activate = extension.activate
export const deactivate = extension.deactivate
