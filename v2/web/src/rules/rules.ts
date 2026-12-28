import { useQueries, useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { Me } from '../api/types'
import { canEverywhere } from '../auth/session'
import { kindDef } from '../service/kinds'
import { PORT_ROLES, settingName, settingText, SETTINGS, parseSetting } from '../inventory/settings'

export interface RuleSet {
  key: string
  title: string
  topic: string
  mode: 'merge' | 'first_match'
  /** Its rules can be for some checks of a host only. */
  checks: boolean
  settings: Array<{ key: string; default: unknown }>
  rules: number
}

/** A condition as the API takes it. */
export type Condition =
  | { kind: 'folder'; folder_id: number; subfolders: boolean }
  | { kind: 'tag'; group_id: number; choice_id: number }
  | { kind: 'label'; key: string; value: string | null }
  | { kind: 'host_group'; host_group_id: number }

/** A condition as the API gives it, with names (null when out of sight). */
export type ConditionView =
  | { kind: 'folder'; folder_id: number; folder: string | null; subfolders: boolean }
  | { kind: 'tag'; group_id: number; group: string; choice_id: number; choice: string | null }
  | { kind: 'label'; key: string; value: string | null }
  | { kind: 'host_group'; host_group_id: number; host_group: string }

export interface Rule {
  id: number
  rule_set: string
  position: number
  conditions: ConditionView[]
  host_name: string | null
  check_name: string | null
  check_types: string[]
  port_roles: string[]
  settings: Record<string, unknown>
  enabled: boolean
  expires_at: string | null
  expired: boolean
  note: string
  matches: number
}

export const useRuleSets = () => useQuery({ queryKey: ['rule-sets'], queryFn: ({ signal }) => api<RuleSet[]>('GET', '/rule-sets', undefined, signal) })

/** Every set's rules, by set key; undefined until all are here. */
export function useAllRules(sets: RuleSet[]) {
  return useQueries({
    queries: sets.map((s) => ({ queryKey: ['rule-sets', s.key, 'rules'], queryFn: ({ signal }: { signal: AbortSignal }) => api<Rule[]>('GET', `/rule-sets/${s.key}/rules`, undefined, signal) })),
    combine: (all) => ({
      error: all.find((q) => q.error)?.error ?? null,
      rules: all.every((q) => q.data) ? new Map(sets.map((s, i) => [s.key, all[i]?.data ?? []])) : undefined,
      refetch: () => all.forEach((q) => void q.refetch()),
    }),
  })
}

/** One rule can reach any host, so changing them takes every site. */
export const mayEditRules = (me: Me) => canEverywhere(me, 'inventory.edit') && (me.access.admin || me.access.scope.length === 0)

/** "All hosts / HQ" -> "HQ". */
const belowRoot = (path: string) => path.replace(/^[^/]+ \/ /, '')

/** What a rule applies to: things that must all match, each with its
 * alternatives. Empty: every host. */
export function appliesTo(rule: Pick<Rule, 'conditions' | 'host_name' | 'check_name' | 'check_types' | 'port_roles'>): Array<{ thing: string; any: string[] }> {
  const out = new Map<string, { thing: string; any: string[] }>()
  const add = (key: string, thing: string, value: string) => {
    const group = out.get(key) ?? { thing, any: [] }
    group.any.push(value)
    out.set(key, group)
  }
  for (const c of rule.conditions) {
    if (c.kind === 'folder') add('folder', 'Folder', `${c.folder === null ? 'one you cannot see' : belowRoot(c.folder)}${c.subfolders ? '' : ' (not below it)'}`)
    else if (c.kind === 'tag') add(`tag:${c.group_id}`, c.group, c.choice ?? 'one you cannot see')
    else if (c.kind === 'label') add(`label:${c.key}`, 'Label', c.value === null ? `${c.key} (any value)` : `${c.key}:${c.value}`)
    else add('host_group', 'Host group', c.host_group)
  }
  if (rule.host_name) add('name', 'Host name', rule.host_name)
  for (const kind of rule.check_types) add('type', 'Type of check', kindDef(kind)?.name ?? kind)
  for (const role of rule.port_roles) add('port', 'Port', PORT_ROLES[role] ?? role)
  if (rule.check_name) add('check', 'Check', rule.check_name)
  return [...out.values()]
}

export const settingsText = (settings: Record<string, unknown>, credentials?: ReadonlyMap<number, string>) => Object.entries(settings).map(([k, v]) => `${settingName(k)}: ${settingText(k, v, credentials)}`)

/** Whether a rule answers a search. */
export function ruleMatches(rule: Rule, query: string, credentials?: ReadonlyMap<number, string>): boolean {
  const text = [...appliesTo(rule).flatMap((a) => [a.thing, ...a.any]), ...settingsText(rule.settings, credentials), rule.note].join(' ').toLowerCase()
  return query.toLowerCase().split(/\s+/).every((w) => text.includes(w))
}

/** Whether a set itself (its title or a setting) answers a search. */
export function setMatches(set: RuleSet, query: string): boolean {
  const text = [set.title, set.topic, ...set.settings.map((s) => settingName(s.key))].join(' ').toLowerCase()
  return query.toLowerCase().split(/\s+/).every((w) => text.includes(w))
}

/** The ids with one moved up or down a place. */
export function moved(ids: number[], id: number, by: -1 | 1): number[] {
  const at = ids.indexOf(id)
  const to = at + by
  if (at < 0 || to < 0 || to >= ids.length) return ids
  const out = ids.filter((i) => i !== id)
  out.splice(to, 0, id)
  return out
}

/** A condition being filled in; `value` is '' until something is picked. */
export interface ConditionDraft {
  /** Tells rows apart. */
  row: number
  kind: Condition['kind']
  /** Folder or host group id, "group:choice" for a tag, "key" or "key:value" for a label. */
  value: string
  subfolders: boolean
}

export function toDraft(c: ConditionView, row: number): ConditionDraft {
  const value =
    c.kind === 'folder' ? String(c.folder_id)
    : c.kind === 'tag' ? `${c.group_id}:${c.choice_id}`
    : c.kind === 'label' ? (c.value === null ? c.key : `${c.key}:${c.value}`)
    : String(c.host_group_id)
  return { row, kind: c.kind, value, subfolders: c.kind === 'folder' ? c.subfolders : true }
}

export function fromDraft({ kind, value, subfolders }: ConditionDraft): Condition {
  if (kind === 'folder') return { kind, folder_id: Number(value), subfolders }
  if (kind === 'host_group') return { kind, host_group_id: Number(value) }
  const at = value.indexOf(':')
  if (kind === 'tag') return { kind, group_id: Number(value.slice(0, at)), choice_id: Number(value.slice(at + 1)) }
  return at < 0 ? { kind, key: value.trim(), value: null } : { kind, key: value.slice(0, at).trim(), value: value.slice(at + 1).trim() }
}

/** The settings a rule gives, from what was typed. In a set of several, a
 * field left empty is one the rule does not give. Settings this page does
 * not know stay as they were. */
export function settingsFrom(set: RuleSet, typed: Record<string, string>, before: Record<string, unknown>): Record<string, unknown> {
  const out: Record<string, unknown> = {}
  for (const { key } of set.settings) {
    const def = SETTINGS.find((s) => s.key === key)
    const text = typed[key] ?? ''
    if (!def) {
      if (key in before) out[key] = before[key]
    } else if (text.trim() !== '' || set.settings.length === 1) out[key] = parseSetting(def, text)
  }
  return out
}
