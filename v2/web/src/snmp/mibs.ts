// MIB files and what is in them. The server part:
// crates/sentinel-server/src/api/mibs.rs and snmp_tool.rs.
import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { Host } from '../host/host'

export interface MibModule {
  name: string
  values: number
  traps: number
  /** Modules it needs that are not there. */
  missing: string[]
}

export interface MibFile {
  id: number
  file: string
  modules: MibModule[]
  bytes: number
  added_by: string
  added_at: number
}

export interface MibLibrary {
  files: MibFile[]
  /** Those that came with Sentinel. */
  shipped: MibModule[]
}

export interface MibProblem {
  module: string
  line: number | null
  text: string
  serious: boolean
}

export interface MibAdded {
  file: string
  result: 'added' | 'replaced' | 'shipped' | 'refused'
  message: string | null
  modules: MibModule[]
  problems: MibProblem[]
}

export interface MibEntry {
  oid: string
  name: string
  module: string | null
  kind: 'folder' | 'value' | 'table' | 'row' | 'column' | 'trap'
  children: number
  readable: boolean
  writable: boolean
  type_name: string
  base: string
  units: string
  words: Array<{ value: number; word: string }>
  index: string[]
  description: string
}

export interface MibPlace {
  entry: MibEntry
  above: MibEntry[]
  below: MibEntry[]
}

/** A value of a device, with its name where a MIB has one. */
export interface SnmpValue {
  oid: string
  name: string
  value: string
  unit: string
  kind: string
}

export interface SnmpAnswer {
  ok: boolean
  message: string
  credential: string
  took_ms: number
  values: SnmpValue[]
  more: boolean
}

export const useMibs = () => useQuery({ queryKey: ['mibs'], queryFn: ({ signal }) => api<MibLibrary>('GET', '/mibs', undefined, signal) })

export const useMibModule = (name: string) =>
  useQuery({ enabled: name !== '', queryKey: ['mibs', 'module', name], queryFn: ({ signal }) => api<{ values: MibEntry[]; traps: MibEntry[] }>('GET', `/mibs/modules/${encodeURIComponent(name)}`, undefined, signal) })

export const useMibPlace = (oid: string, enabled = true) =>
  useQuery({ enabled, queryKey: ['mibs', 'tree', oid], queryFn: ({ signal }) => api<MibPlace>('GET', `/mibs/tree?at=${encodeURIComponent(oid)}`, undefined, signal) })

const KINDS = ['network', 'ups', 'printer', 'device']

/** Hosts whose device could answer. */
export function useSnmpHosts(): Host[] {
  const all = useQuery({ queryKey: ['hosts', 'all'], queryFn: ({ signal }) => api<Host[]>('GET', '/hosts', undefined, signal) })
  return (all.data ?? []).filter((h) => KINDS.includes(h.kind)).sort((a, b) => a.name.localeCompare(b.name))
}

/** Modules that have something to ask for: people's own first. */
export function modulesToAsk(library: MibLibrary | undefined): string[] {
  const names = (list: MibModule[]) =>
    list
      .filter((m) => m.values > 0)
      .map((m) => m.name)
      .sort((a, b) => a.localeCompare(b))
  return library ? [...names(library.files.flatMap((f) => f.modules)), ...names(library.shipped)] : []
}

const count = (n: number, one: string) => `${n.toLocaleString('en-US')} ${one}${n === 1 ? '' : 's'}`

/** "214 values, 6 traps". */
export const contents = (m: Pick<MibModule, 'values' | 'traps'>) => [count(m.values, 'value'), ...(m.traps ? [count(m.traps, 'trap')] : [])].join(', ')

/** The oid of everything above, from the top: "1.3" -> ["", "1"]. */
export function above(oid: string): string[] {
  const parts = oid === '' ? [] : oid.split('.')
  return parts.map((_, i) => parts.slice(0, i).join('.'))
}

/** What to ask a device for to get this one value; null for what has none
 * of its own, such as a folder. */
export const oneValue = (e: Pick<MibEntry, 'kind' | 'oid' | 'readable'>) => (e.kind === 'value' && e.readable ? `${e.oid}.0` : null)

/** A file as the server takes it. */
export async function encoded(file: File): Promise<{ name: string; content: string }> {
  const bytes = new Uint8Array(await file.arrayBuffer())
  let text = ''
  // In parts: a call takes only so many arguments.
  for (let i = 0; i < bytes.length; i += 32_768) text += String.fromCharCode(...bytes.subarray(i, i + 32_768))
  return { name: file.name, content: btoa(text) }
}
