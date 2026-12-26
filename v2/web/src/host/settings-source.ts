import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'

export type Source =
  | { kind: 'check' }
  | { kind: 'host' }
  | { kind: 'rule'; rule_id: number }
  | { kind: 'folder'; folder_id: number; folder_name: string }
  | { kind: 'profile'; profile: string }
  | { kind: 'global' }

export interface EffectiveSetting {
  key: string
  value: unknown
  source: Source
  set_here: boolean
}

export interface RuleSetExplain {
  rule_set: string
  title: string
  rules: Array<{ rule_id: number; position: number; matched: boolean; reason: string | null; gives: string[] }>
  settings: EffectiveSetting[]
}

/** Where a setting's value comes from, in words. */
export function sourceText(source: Source, sets: RuleSetExplain[] = []): string {
  switch (source.kind) {
    case 'check':
      return 'Set on this service'
    case 'host':
      return 'Set on this host'
    case 'rule': {
      const set = sets.find((s) => s.rules.some((r) => r.rule_id === source.rule_id))
      const rule = set?.rules.find((r) => r.rule_id === source.rule_id)
      return set && rule ? `Rule ${rule.position + 1} of ${set.title}` : 'A rule'
    }
    case 'folder':
      return `Folder ${source.folder_name}`
    case 'profile':
      return `Device profile ${source.profile}`
    case 'global':
      return 'Default for everything'
  }
}

/** Every setting of a host, with where it comes from and why. */
export const useHostRules = (host: number, enabled = true) =>
  useQuery({ queryKey: ['host', host, 'rules'], queryFn: ({ signal }) => api<RuleSetExplain[]>('GET', `/hosts/${host}/rules`, undefined, signal), enabled })
