import { settingName, settingText } from '../inventory/settings'
import { valueText } from './details'

/** What a version of the configuration is about (`Part` in versions/doc.rs). */
export type Part = 'time_period' | 'tag_group' | 'folder' | 'host_group' | 'credential' | 'alert_channel' | 'alert_template' | 'rule' | 'rule_set' | 'alert_action'

/** One difference between two versions. */
export interface ConfigChange {
  part: Part
  name: string
  action: 'added' | 'changed' | 'removed'
  fields: Array<{ path: string; before: unknown; after: unknown }>
}

export interface Version {
  id: number
  /** Unix seconds. */
  at: number
  people: string[]
  restored_from: number | null
  changes: ConfigChange[]
  first: boolean
}

export interface RestorePlan {
  changes: ConfigChange[]
  kept: Array<{ part: Part; name: string; why: string }>
  based_on: string
}

/** What importing a file does. */
export interface ImportPlan extends RestorePlan {
  /** The new rules, and how many hosts each matches. */
  rules: Array<{ name: string; hosts: number }>
}

/** What a file can have (`Section` in versions/share.rs). */
export const SECTIONS = [
  { key: 'folders', label: 'Folders and sites' },
  { key: 'rules', label: 'Thresholds and settings' },
  { key: 'actions', label: 'Alert actions' },
  { key: 'alert_texts', label: 'Alert messages' },
  { key: 'host_groups', label: 'Host groups' },
  { key: 'tag_groups', label: 'Tags' },
  { key: 'time_periods', label: 'Time periods' },
] as const
export type Section = (typeof SECTIONS)[number]['key']

const PARTS: Record<Part, string> = {
  time_period: 'Time period',
  tag_group: 'Tag group',
  folder: 'Folder',
  host_group: 'Host group',
  credential: 'Credential',
  alert_channel: 'Alert channel',
  alert_template: 'Alert message',
  rule: 'Rule',
  rule_set: 'Order of rules',
  alert_action: 'Alert action',
}

/** "Folder HQ / Server room". */
export const partText = (c: { part: Part; name: string }) => `${PARTS[c.part]} ${c.name || 'All hosts'}`

type Obj = Record<string, unknown>
const isObject = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v)

function conditionText(c: unknown): string {
  if (!isObject(c)) return valueText(c)
  const { kind, not, ...rest } = c
  const text = (() => {
    switch (kind) {
      case 'folder':
        return `${valueText(rest.folder ?? rest.folders) === 'nothing' ? 'All hosts' : valueText(rest.folder ?? rest.folders)}${rest.subfolders === false ? ' (not below it)' : ''}`
      case 'tag':
        return `${String(rest.tag_group)}: ${valueText(rest.choice ?? rest.choices)}`
      case 'label':
        return `${String(rest.key)}${rest.value ? `:${String(rest.value)}` : ' (any value)'}`
      default:
        return Object.values(rest).map(valueText).join(' ')
    }
  })()
  return not === true ? `not ${text}` : text
}

const FIELDS: Record<string, string> = { host_name: 'host name', check_name: 'check name', check_types: 'types of check', port_roles: 'ports for', expires_at: 'ends', conditions: 'applies to', time_zone: 'time zone', outside_of: 'outside of', inside: 'inside', body: 'text' }
const LONG = 120

/** What differs, one line each. Hours, steps and long texts only by name. */
export function fieldLines(c: ConfigChange): string[] {
  return c.fields.map(({ path, before, after }) => {
    const dot = path.indexOf('.')
    const first = dot < 0 ? path : path.slice(0, dot)
    const rest = dot < 0 ? '' : path.slice(dot + 1)
    let name = [FIELDS[first] ?? first.replaceAll('_', ' '), rest.replaceAll('_', ' ')].filter(Boolean).join(' ')
    let text = valueText
    if (first === 'settings' && rest && c.part !== 'alert_channel') {
      name = settingName(rest)
      text = (v) => (v === null || v === undefined ? 'not set' : settingText(rest, v))
    } else if (first === 'tags') {
      name = `tag ${rest}`
    } else if (path === 'inside') {
      text = (v) => (v ? String(v).replaceAll('/', ' / ') : 'All hosts')
    } else if (path === 'conditions') {
      text = (v) => (Array.isArray(v) && v.length > 0 ? v.map(conditionText).join(', ') : 'everything')
    } else if (path === 'site') {
      text = (v) => (isObject(v) ? 'yes' : 'no')
    }
    const [a, b] = [text(before), text(after)]
    return ['steps', 'hours', 'dates', 'notes', 'body'].includes(path) || a.length + b.length > LONG ? `${name} changed` : `${name}: ${a} → ${b}`
  })
}

const SHOWN = 3

/** "Folder HQ changed, Rule ... added, and 4 more". */
export function summary(v: Version): string {
  if (v.changes.length === 0) return v.first ? 'The oldest version' : 'Nothing'
  const some = v.changes.slice(0, SHOWN).map((c) => (c.part === 'rule_set' ? `${partText(c)} changed` : `${partText(c)} ${c.action}`))
  const more = v.changes.length - some.length
  return some.join(', ') + (more > 0 ? `, and ${more} more` : '')
}
