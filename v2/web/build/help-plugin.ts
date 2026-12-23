import { fileURLToPath } from 'node:url'
import type { Plugin } from 'vite'
import { loadHelp } from './help'

const ID = 'virtual:help'
const RESOLVED = `\0${ID}`
const HELP_DIR = fileURLToPath(new URL('../../help/', import.meta.url))
const SRC_DIR = fileURLToPath(new URL('../src/', import.meta.url))

/** Serves the articles as `virtual:help`; a broken link fails the build. */
export function helpPlugin(): Plugin {
  return {
    name: 'sentinel-help',
    resolveId: (id) => (id === ID ? RESOLVED : undefined),
    buildStart() {
      loadHelp(HELP_DIR, SRC_DIR)
    },
    load(id) {
      if (id !== RESOLVED) return
      return `export const articles = JSON.parse(${JSON.stringify(JSON.stringify(loadHelp(HELP_DIR, SRC_DIR)))})`
    },
    configureServer(server) {
      server.watcher.add(HELP_DIR)
      server.watcher.on('change', (file) => {
        if (!file.startsWith(HELP_DIR)) return
        const mod = server.moduleGraph.getModuleById(RESOLVED)
        if (mod) server.moduleGraph.invalidateModule(mod)
        server.ws.send({ type: 'full-reload' })
      })
    },
  }
}
