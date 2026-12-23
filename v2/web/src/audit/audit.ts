import { settingName } from '../inventory/settings'

/** `GET /audit`. */
export interface AuditEntry {
  seq: number
  at: string
  actor_kind: string
  actor: string
  action: string
  outcome: 'success' | 'failure' | 'denied'
  target_type?: string | null
  target_id?: string | null
  target_name?: string | null
  source_ip?: string | null
  detail: Record<string, unknown> | null
  diff: Array<{ path: string; before: unknown; after: unknown }>
}

/** `POST /audit/verify`. */
export interface AuditCheck {
  intact: boolean
  broken_at?: number | null
  problem?: string | null
  entries: number
  newest_hash?: string | null
}

export const KINDS = [
  { value: 'sign_in', label: 'Sign-ins' },
  { value: 'people', label: 'Users, roles and tokens' },
  { value: 'hosts', label: 'Hosts and services' },
  { value: 'organizing', label: 'Folders, rules and tags' },
  { value: 'server', label: 'Sentinel itself' },
]

/** Hours back; the page starts with a week. */
export const PERIODS = [
  { value: '24', label: 'last 24 hours' },
  { value: '720', label: 'last 30 days' },
  { value: '8760', label: 'last year' },
  { value: 'all', label: 'everything' },
]

const OBJECTS: Record<string, string> = {
  user_access: 'access',
  api_token: 'API token',
  host_setting: 'host setting',
  folder_setting: 'folder setting',
  host_group: 'host group',
  host_bulk_edit: 'several hosts',
  rule_set: 'order of rules',
  tag_group: 'tag group',
}

const words = (s: string) => OBJECTS[s] ?? s.replaceAll('_', ' ')

const VERBS: Record<string, string> = { create: 'Added', update: 'Changed', delete: 'Deleted', revoke: 'Revoked' }

const ACTIONS: Record<string, string> = {
  'auth.password': 'Password',
  'auth.mfa': 'Second step',
  'auth.passkey_sign_in': 'Signed in with a passkey',
  'auth.sign_out': 'Signed out',
  'auth.sign_out_everywhere': 'Signed out everywhere',
  'auth.sign_out_others': 'Signed out other devices',
  'auth.session_ended': 'Ended a session',
  'auth.lockout': 'Locked out',
  'auth.mfa_enrolled': 'Set up a second step',
  'auth.passkey_added': 'Added a passkey',
  'auth.passkey_removed': 'Removed a passkey',
  'auth.password_reset_request': 'Asked for a password reset',
  'auth.password_reset': 'Reset a password',
  'auth.recovery_codes_regenerated': 'Made new recovery codes',
  'user.password_set': 'Set a password',
  'user.mfa_reset': 'Removed a second step',
  'invitation.create': 'Invited',
  'invitation.accept': 'Accepted an invitation',
  'invitation.revoke': 'Took back an invitation',
  'hosts.clone': 'Cloned a host',
  'hosts.bulk_edit': 'Changed several hosts',
  'host_bulk_edit.update': 'Changed several hosts',
  'labels.host.set': 'Set labels',
  'tags.host.set': 'Set a tag',
  'tags.folder.set': 'Set a tag',
  'tags.host.dismiss': 'Dismissed a tag guess',
  'tags.group.create': 'Added tag group',
  'tags.group.update': 'Changed tag group',
  'tags.group.delete': 'Deleted tag group',
  'tags.reset': 'Reset the built-in tags',
  'tools.traceroute': 'Ran a traceroute',
  'setup.admin_create': 'Made the first administrator',
  'setup.finish': 'Finished setup',
  'secrets.key_registered': 'Registered the secrets key',
  'secrets.key_mismatch': 'Wrong secrets key',
  'security.breached_list_loaded': 'Loaded the breached password list',
  'audit.export': 'Downloaded the audit log',
}

/** "Changed host", "Failed: Password". */
export function actionText(e: Pick<AuditEntry, 'action'>): string {
  const known = ACTIONS[e.action]
  if (known) return known
  const parts = e.action.split('.')
  const verb = VERBS[parts.at(-1) ?? '']
  return verb && parts.length === 2 ? `${verb} ${words(parts[0] ?? '')}` : e.action.replaceAll(/[._]/g, ' ')
}

export const OUTCOMES = { success: null, failure: 'Failed', denied: 'Refused' } as const

export function objectText(e: AuditEntry): string {
  if (e.target_type === 'setting') return settingName(e.target_id ?? '')
  if (e.target_name) return e.target_type?.endsWith('_setting') ? settingName(e.target_name) : e.target_name
  if (!e.target_type) return '—'
  return e.target_id ? `${words(e.target_type)} ${e.target_id}` : words(e.target_type)
}

export function valueText(v: unknown): string {
  if (v === null || v === undefined || v === '') return 'nothing'
  if (v === true) return 'yes'
  if (v === false) return 'no'
  if (Array.isArray(v) && v.every((x) => typeof x !== 'object')) return v.length ? v.join(', ') : 'nothing'
  return typeof v === 'object' ? JSON.stringify(v) : String(v)
}

type Change = AuditEntry['diff'][number]

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v)

// Worked out from other fields, which are shown.
const DERIVED = new Set(['notes_html', 'folder_path', 'state_since', 'site_id', 'web_link'])

/** The fields that changed. For something added or deleted, all it had. */
export function changes(e: AuditEntry): Change[] {
  const [first] = e.diff
  if (e.diff.length === 1 && first?.path === '') {
    const before = isObject(first.before) ? first.before : {}
    const after = isObject(first.after) ? first.after : {}
    return [...new Set([...Object.keys(before), ...Object.keys(after)])]
      .map((path) => ({ path, before: before[path], after: after[path] }))
      .filter((c) => !DERIVED.has(c.path) && valueText(c.before) !== valueText(c.after))
  }
  // Labels note both lists instead of a change.
  if (e.diff.length === 0 && e.detail && 'before' in e.detail && 'after' in e.detail) return [{ path: 'labels', before: e.detail.before, after: e.detail.after }]
  return e.diff.filter((c) => !DERIVED.has(c.path))
}

const REASONS: Record<string, string> = {
  unknown_user: 'no such user',
  wrong_password: 'wrong password',
  wrong_code: 'wrong code',
}

/** What the entry noted besides its change. */
export function notes(e: AuditEntry): Array<{ name: string; value: string }> {
  return Object.entries(e.detail ?? {})
    .filter(([k, v]) => !['change_id', 'before', 'after', 'host'].includes(k) && v !== null && !(k === 'reason' && v === 'ok'))
    .map(([k, v]) => ({ name: k.replaceAll('_', ' '), value: k === 'reason' ? (REASONS[String(v)] ?? valueText(v).replaceAll('_', ' ')) : valueText(v) }))
}

/** One line for the table. */
export function detailText(e: AuditEntry): string {
  if (/\.(create|delete)$/.test(e.action) && e.diff.length > 0) return ''
  const changed = changes(e)
  const lines = changed.length > 0 ? changed.map((d) => `${d.path.replaceAll('_', ' ')}: ${valueText(d.before)} → ${valueText(d.after)}`) : notes(e).map((n) => `${n.name}: ${n.value}`)
  return lines.slice(0, 2).join(' · ') + (lines.length > 2 ? ` · ${lines.length - 2} more` : '')
}

export const PROBLEMS: Record<string, string> = {
  gap: 'an entry before it is missing',
  link: 'it does not follow the entry before it, so an earlier one was rewritten',
  hash: 'it was changed after it was written',
}
