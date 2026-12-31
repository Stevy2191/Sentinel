// What is chosen for found devices before they are hosts.
import type { HostKind } from '../host/host-kinds'
import { parseLabels } from '../inventory/labels'
import { SETTINGS, parseSetting, settingInput, type SettingDef } from '../inventory/settings'
import type { Picked } from '../list/picking'
import type { Found, Wish } from './discovery'

/** One device on its way in. */
export interface Draft {
  found: Found
  name: string
  kind: HostKind
  folder: number
  /** Names of the checks it does not get. */
  without: string[]
  /** Why it was refused. */
  error: string | null
}

export const draftOf = (found: Found, error: string | null = null): Draft => ({ found, name: found.name, kind: found.kind, folder: found.folder.id, without: [], error })

/** What all of them get. */
export interface Shared {
  /** Choice by tag group; none when it is filled in as for every host. */
  tags: Record<number, string>
  labels: string
  /** As typed, by key. */
  settings: Record<string, string>
  parents: Picked[]
}

export const NOTHING: Shared = { tags: {}, labels: '', settings: {}, parents: [] }

/** Settings that one form can set on many hosts. */
export const OFFERED_SETTINGS = SETTINGS.filter((s) => s.kind !== 'levels')

/** What a setting starts with: the value it has without being set here. */
export function firstValue(def: SettingDef, inherited: unknown): string {
  if (inherited !== undefined && inherited !== null) return settingInput(inherited)
  if (def.kind === 'yes_no') return 'false'
  return def.kind === 'choice' ? (Object.keys(def.options ?? {})[0] ?? '') : ''
}

const NEEDS_VALUE = new Set<SettingDef['kind']>(['seconds', 'count', 'time_zone'])
/** Settings that were added and not filled in. */
export const unfilled = (settings: Shared['settings']) => OFFERED_SETTINGS.filter((s) => NEEDS_VALUE.has(s.kind) && settings[s.key]?.trim() === '').map((s) => s.name)

/** The value they all have, or null. */
export function common<T>(all: T[]): T | null {
  const [first] = all
  return first !== undefined && all.every((x) => x === first) ? first : null
}

/** Names that two of them would get. */
export function sameNames(drafts: Draft[]): ReadonlySet<string> {
  const seen = new Set<string>()
  const out = new Set<string>()
  for (const d of drafts) {
    const name = d.name.trim().toLowerCase()
    if (seen.has(name)) out.add(name)
    seen.add(name)
  }
  return out
}

export function toWish(d: Draft, shared: Shared): Wish {
  return {
    id: d.found.id,
    name: d.name.trim(),
    kind: d.kind,
    folder_id: d.folder,
    checks: d.found.checks.map((c) => c.name).filter((n) => !d.without.includes(n)),
    tags: Object.entries(shared.tags)
      .filter(([, choice]) => choice !== '')
      .map(([group, choice]) => ({ group_id: Number(group), choice_id: Number(choice) })),
    labels: Object.fromEntries(parseLabels(shared.labels).labels.map((l) => [l.key, l.value])),
    settings: Object.fromEntries(OFFERED_SETTINGS.flatMap((s) => (s.key in shared.settings ? [[s.key, parseSetting(s, shared.settings[s.key] ?? '')]] : []))),
    parents: shared.parents.map((p) => p.id),
  }
}
