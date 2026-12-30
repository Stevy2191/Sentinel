import { CHECK_MODES, FIELDS } from '../host/host'
import { SEVERITIES } from '../host/triggers'
import { duration, SETTINGS, settingName, settingText } from '../inventory/settings'
import { KINDS as CHECKS, paramText } from '../service/kinds'
import { scopeName, type TokenScope } from '../tokens/tokens'
import type { AuditEntry } from './audit'

// What an entry changed, or noted, in words. Entries cannot be rewritten,
// so all of it happens when they are shown.

/** A field that changed, ready to show. */
export interface Change {
  name: string
  before: string
  after: string
  /** Its value is never written down. */
  secret?: boolean
}

/** Server settings, as the Settings and Authentication pages call them. */
const SERVER_SETTINGS: Record<string, string> = {
  'general.server_name': 'Server name',
  'general.external_url': 'Web address',
  'look.theme': 'Theme',
  'look.fun': 'Jokes',
  'look.eye': 'Living eye',
  'maps.tiles': 'Background of the site map',
  'maps.tiles_url': 'Map server',
  'maps.tiles_credit': 'Credit of the map server',
  'maps.search': 'Address search',
  'maps.search_url': 'Address search server',
  'smtp.host': 'Mail server',
  'smtp.port': 'Mail port',
  'smtp.security': 'Mail encryption',
  'smtp.username': 'Mail user name',
  'smtp.password': 'Mail password',
  'smtp.from': 'Mail sender',
  'heartbeat.url': 'Heartbeat address',
  'updates.look': 'Look for updates once a day',
  'on_call.enabled': 'On-call',
  'assistants.enabled': 'AI assistants',
  'assistants.small_actions': 'Small actions of AI assistants',
  'hosts.retired_after_days': 'Days down until a host may be retired',
  'security.session_idle_minutes': 'Minutes until people are signed out',
  'security.breached_password_check_online': 'Look up breached passwords online',
  'security.local_networks': 'Networks local accounts may sign in from',
  'security.admin_sign_in_notice': 'Tell administrators when another signs in',
  'directory.enabled': 'Sign in with Active Directory',
  'directory.servers': 'Domain controllers',
  'directory.account': 'Account to look people up with',
  'directory.password': 'Password to look people up with',
  'directory.ca': 'Certificate authority of Active Directory',
  'microsoft.enabled': 'Sign in with Microsoft',
  'microsoft.tenant_id': 'Microsoft directory ID',
  'microsoft.client_id': 'Microsoft application ID',
  'microsoft.client_secret': 'Microsoft client secret',
  'microsoft.always_second_step': 'Microsoft always asks for a second step',
  'changes.review_all': 'Review every change',
  'alerts.digest_seconds': 'Seconds between two alerts',
  'alerts.ack_link_hours': 'Hours a link to acknowledge works',
  'alerts.jokes': 'Jokes in alerts',
  'alerts.storm_messages': 'Alerts in 10 minutes before they slow down',
  'retention.metrics_raw_days': 'Days to keep every measurement',
  'retention.metrics_5m_days': 'Days to keep 5-minute averages',
  'retention.metrics_1h_days': 'Days to keep hourly averages',
  'retention.state_history_days': 'Days to keep state changes',
  'retention.delivery_log_days': 'Days to keep sent messages',
  'retention.device_configs_days': 'Days to keep old configurations',
  'scheduler.concurrency_icmp': 'Pings at once',
  'scheduler.concurrency_tcp': 'Port checks at once',
  'scheduler.concurrency_http': 'Website checks at once',
  'scheduler.concurrency_dns': 'DNS checks at once',
  'scheduler.concurrency_snmp': 'SNMP devices read at once',
  'scheduler.concurrency_latency': 'Latency targets at once',
}

export const anySettingName = (key: string) => SERVER_SETTINGS[key] ?? settingName(key)

const NAMES: Record<string, string> = {
  ...FIELDS,
  parent_id: 'inside',
  disabled: 'turned off',
  display_name: 'full name',
  must_change_password: 'must change the password',
  second_step_required: 'asked for a second step',
  role_ids: 'roles',
  scope: 'where',
  secrets_set: 'stored secrets',
  secrets_changed: 'secrets',
  push_url: 'web address to call',
  recovery: 'ends when',
  expression: 'problem when',
  expires_at: 'ends',
  host_name: 'host name',
  check_name: 'check name',
  check_types: 'types of check',
  port_roles: 'ports for',
  object_id: 'object ID',
  conditions: 'applies to',
  called: 'its name',
  vlan: 'VLAN',
  dhcp_first: 'first DHCP address',
  dhcp_last: 'last DHCP address',
}

const VALUES: Record<string, Record<string, string>> = {
  check_mode: { ...Object.fromEntries(CHECK_MODES.map((m) => [m.value, m.label])), agent: 'The Sentinel agent', self: 'Sentinel itself' },
  check_target: { address: 'Address', dns_name: 'DNS name' },
  severity: Object.fromEntries(SEVERITIES.map((s) => [s.value, s.label])),
  source: { local: 'Local account', ad: 'Active Directory', entra: 'Microsoft' },
}

/** As the roles page calls them (`PERMISSIONS` in access.rs). */
const PERMISSIONS: Record<string, string> = {
  'inventory.edit': 'Edit inventory',
  'configs.view': 'See secrets in configurations',
  'media.view': 'See who watches what',
  'problems.act': 'Work on problems',
  'tools.use': 'Use tools',
  'users.manage': 'Manage users',
  'settings.manage': 'Manage settings',
  'credentials.manage': 'Manage credentials',
  'audit.view': 'Read the audit log',
  'devices.configure': 'Change network devices',
  'servers.act': 'Act on servers',
  'api.use': 'Use the API',
}

// Worked out from other fields, or bookkeeping that means nothing to people.
const DERIVED = new Set(['id', 'host_id', 'notes_html', 'state_since', 'site_id', 'web_link', 'token_version', 'built_in', 'admin', 'users', 'rule_set'])

const HIDDEN = '[redacted]'

type Obj = Record<string, unknown>
const isObject = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v)

const plain = (s: string) => s.replaceAll('_', ' ')

export function valueText(v: unknown): string {
  if (v === null || v === undefined || v === '') return 'nothing'
  if (v === true) return 'yes'
  if (v === false) return 'no'
  if (v === HIDDEN) return 'hidden'
  if (Array.isArray(v)) return v.length > 0 ? v.map(valueText).join(', ') : 'nothing'
  if (isObject(v)) {
    const parts = Object.entries(v).filter(([, x]) => x !== null && x !== '')
    return parts.length > 0 ? parts.map(([k, x]) => `${plain(k)} ${valueText(x)}`).join(', ') : 'nothing'
  }
  return String(v)
}

/** The name an id had then. */
function named(e: AuditEntry, kind: string, id: unknown, what = plain(kind)): string {
  return e.names?.[`${kind}:${String(id)}`] ?? `${what} ${String(id)}`
}

const choiceText = (e: AuditEntry, t: Obj) => e.names?.[`tag_choice:${String(t.group_id)}:${String(t.choice_id)}`] ?? `choice ${String(t.choice_id)}`

function conditionText(e: AuditEntry, c: unknown): string {
  if (!isObject(c)) return valueText(c)
  switch (c.kind) {
    case 'folder':
      return `${named(e, 'folder', c.folder_id)}${c.subfolders === false ? ' (not below it)' : ''}`
    case 'tag':
      return `${named(e, 'tag_group', c.group_id)}: ${choiceText(e, c)}`
    case 'label':
      return `${String(c.key)}${c.value === null || c.value === undefined ? ' (any value)' : `:${String(c.value)}`}`
    case 'host_group':
      return named(e, 'host_group', c.host_group_id)
    default:
      return valueText(c)
  }
}

/** A long list of hosts says more as a number. */
function hostsText(e: AuditEntry, ids: unknown[]): string {
  const names = ids.map((id) => e.names?.[`host:${String(id)}`])
  return ids.length > 0 && ids.length <= 10 && names.every(Boolean) ? names.join(', ') : ids.length === 1 ? '1 host' : ids.length > 0 ? `${ids.length} hosts` : 'nothing'
}

/** A field's value in words. */
function fieldText(e: AuditEntry, key: string, v: unknown): string {
  if (key === 'scope' && Array.isArray(v)) return v.length > 0 ? v.map((id) => named(e, 'folder', id)).join(', ') : 'everywhere'
  if (key === 'conditions' && Array.isArray(v)) return v.length > 0 ? v.map((c) => conditionText(e, c)).join(', ') : 'every host'
  if (v === null || v === undefined || v === '') return 'nothing'
  if (typeof v === 'string' && v !== HIDDEN) return VALUES[key]?.[v] ?? v
  if (key === 'parent_id' || key === 'folder_id') return named(e, 'folder', v)
  if (key === 'role_ids' && Array.isArray(v)) return v.map((id) => named(e, 'role', id)).join(', ') || 'nothing'
  if (key === 'roles' && Array.isArray(v)) return v.map((r) => (isObject(r) ? String(r.name) : valueText(r))).join(', ') || 'nothing'
  if (key === 'permissions' && Array.isArray(v)) return v.map((p) => PERMISSIONS[String(p)] ?? String(p)).join(', ') || 'nothing'
  if (key === 'hosts' && Array.isArray(v)) return hostsText(e, v)
  if (key === 'links' && Array.isArray(v)) return v.map((l) => (isObject(l) ? String(l.title || l.url) : valueText(l))).join(', ') || 'nothing'
  if (key === 'secrets_changed' && Array.isArray(v)) return v.map((s) => (isObject(s) ? `${plain(String(s.field))} ${String(s.change)}` : valueText(s))).join(', ') || 'nothing'
  if (key === 'settings' && isObject(v)) return Object.entries(v).map(([k, x]) => `${settingName(k)}: ${settingText(k, x)}`).join(', ') || 'nothing'
  if (key === 'grants' && Array.isArray(v)) return v.map((g) => (isObject(g) ? grantText(e, g) : valueText(g))).join('; ') || 'nothing'
  return valueText(v)
}

function grantText(e: AuditEntry, g: Obj): string {
  const what = fieldText(e, 'permissions', g.permissions)
  const groups = Array.isArray(g.host_groups) ? g.host_groups : []
  return `${what} ${g.everywhere ? 'everywhere' : `on ${groups.map((id) => named(e, 'host_group', id)).join(', ')}`}`
}

/** A check's setting, when every kind of check that has it calls it the same. */
function paramOf(key: string) {
  const all = CHECKS.flatMap((k) => k.fields.filter((f) => f.key === key))
  return all.every((f) => f.label === all[0]?.label) ? all[0] : undefined
}

function change(e: AuditEntry, path: string, before: unknown, after: unknown): Change {
  const secret = before === HIDDEN || after === HIDDEN
  const make = (name: string, text: (v: unknown) => string): Change => ({ name, before: text(before), after: text(after), ...(secret && { secret }) })

  if (path === 'value' || path === 'value.sealed') {
    const key = settingKey(e)
    return make('value', (v) => {
      if (isObject(v) && 'sealed' in v) return 'hidden'
      return v !== undefined && SETTINGS.some((s) => s.key === key) ? settingText(key, v) : valueText(v)
    })
  }
  if (path === 'folder_path' || path === 'path') {
    // A folder's own path ends with its name; the rest is where it is.
    return make(path === 'path' ? 'inside' : 'folder', (v) => {
      if (!Array.isArray(v)) return 'nothing'
      return (path === 'path' ? v.slice(0, -1) : v).join(' / ') || 'All hosts'
    })
  }
  const [first = '', ...rest] = path.split('.')
  if (first === 'params' && rest.length > 0) {
    const f = paramOf(rest.join('.'))
    if (f) return make(f.label, (v) => (v === null || v === undefined ? 'standard' : v === HIDDEN ? 'hidden' : paramText(f, { [f.key]: v }).text))
    return make(plain(rest.join(' ')), valueText)
  }
  // Several hosts at once: "Tag: Role", "Setting: check.interval_seconds".
  if (first === 'fields' && rest.length > 0) return make(rest.join('.').replace(/^Setting: (.*)$/, (_, key: string) => settingName(key)), valueText)
  if (first === 'site' && rest.length === 0) return make('site', (v) => (isObject(v) ? 'yes' : 'no'))
  return make([NAMES[first] ?? plain(first), ...rest.map(plain)].join(' ').trim(), (v) => fieldText(e, rest.at(-1) ?? first, v))
}

/** `folder_setting` entries are about "6:check.max_attempts". */
export function settingKey(e: AuditEntry): string {
  const id = e.target_id ?? ''
  return e.target_type?.endsWith('_setting') ? id.slice(id.indexOf(':') + 1) : id
}

/** The fields that changed. For something added or deleted, all it had. */
export function changes(e: AuditEntry): Change[] {
  let diff = e.diff
  const [first] = diff
  if (diff.length === 1 && first?.path === '') {
    const before = isObject(first.before) ? first.before : {}
    const after = isObject(first.after) ? first.after : {}
    diff = [...new Set([...Object.keys(before), ...Object.keys(after)])].map((path) => ({ path, before: before[path], after: after[path] }))
    if (e.target_type?.endsWith('setting')) diff = diff.filter((d) => d.path === 'value')
  } else if (diff.length === 0 && e.detail && 'before' in e.detail && 'after' in e.detail) {
    // Labels note both lists instead of a change.
    diff = [{ path: 'labels', before: e.detail.before, after: e.detail.after }]
  }
  if (e.target_type === 'rule_set') return [{ name: 'order', before: 'as it was', after: 'rearranged' }]

  const paths = new Set(diff.map((d) => d.path))
  const skip = (path: string) =>
    DERIVED.has(path) ||
    // The path says it in names; the id stands in where there is none.
    (path === 'folder_id' && paths.has('folder_path')) ||
    (path === 'parent_id' && paths.has('path')) ||
    // A renamed folder's path changes with its name.
    (path === 'path' && !paths.has('parent_id')) ||
    (path === 'position' && e.target_type === 'rule') ||
    // Every grant's permissions together.
    (path === 'permissions' && paths.has('grants'))
  const out = diff.filter((d) => !skip(d.path)).map((d) => change(e, d.path, d.before, d.after))
  return first?.path === '' ? out.filter((c) => c.before !== c.after) : out
}

const REASONS: Record<string, string> = {
  unknown_user: 'No such user',
  wrong_password: 'Wrong password',
  wrong_code: 'Wrong code',
  locked: 'Locked for now after too many tries',
  disabled: 'The account is turned off',
  not_verified: 'The passkey did not match',
  no_challenge: 'It took too long',
  unknown_passkey: 'Unknown passkey',
  no_such_account: 'No such account',
  rate_limited: 'Asked too often',
  sent: 'Link sent',
  password: 'Second step next',
  no_group: 'In no group that gives access',
  directory_disabled: 'Turned off in Active Directory',
  directory_expired: 'Expired in Active Directory',
  directory_gone: 'No longer in Active Directory',
  directory_out: 'No access through Active Directory',
  directory_locked: 'Locked in Active Directory',
  directory_refused: 'Active Directory does not let the account sign in now',
  directory_unavailable: 'Active Directory did not answer',
  must_change: 'The Windows password has expired',
  use_microsoft: 'Has to sign in with Microsoft',
  network: 'Not from a network for local accounts',
  too_many_groups: 'In more groups than Microsoft lists',
  name_taken: 'Another account has the name',
  not_local: 'A passkey is only a second step for this account',
  other_account: 'Another Microsoft account',
  no_second_step: 'Microsoft asked for no second step',
  no_time: 'Microsoft did not say when they signed in',
  not_recent: 'Not signed in again there',
}

const METHODS: Record<string, string> = { password: 'Password', microsoft: 'Microsoft', passkey: 'Passkey', totp: 'Authenticator app', authenticator: 'Authenticator app', recovery_code: 'Recovery code', recovery: 'Recovery code' }

const count = (n: unknown, one: string, many = `${one}s`) => `${String(n)} ${n === 1 ? one : many}`

/** What the entry noted besides its change, as short sentences. */
export function notes(e: AuditEntry): string[] {
  const d = e.detail ?? {}
  const reason = d.reason === undefined || d.reason === 'ok' ? [] : [REASONS[String(d.reason)] ?? sentence(plain(String(d.reason)))]
  switch (e.action) {
    case 'auth.microsoft':
      return [...reason, ...(d.reason === 'ok' ? [d.second_step === true ? 'With a second step there' : 'Without a second step there'] : [])]
    case 'auth.passkey_sign_in':
    case 'auth.password':
    case 'auth.password_reset_request':
    case 'auth.directory_out':
      return reason
    case 'auth.mfa':
    case 'auth.mfa_enrolled':
      return [...reason, ...(d.method ? [METHODS[String(d.method)] ?? sentence(plain(String(d.method)))] : []), ...(d.replaced === true ? ['It replaced the one before'] : [])]
    case 'auth.lockout':
      return [`For ${duration(Number(d.seconds))}, after ${String(d.failures)} wrong ${d.step === 'mfa' ? 'codes' : 'passwords'}`]
    case 'auth.address_blocked':
      return [`${String(d.failures)} failed sign-ins in ${String(d.minutes)} min`]
    case 'auth.sign_out_everywhere':
    case 'auth.sign_out_others':
      return [count(d.sessions, 'session')]
    case 'user.password_set':
      return [d.by_self === true ? 'Their own password' : 'Set by someone else', ...(d.must_change === true ? ['They must change it at the next sign-in'] : [])]
    case 'invitation.create':
      return d.email ? [`Sent to ${String(d.email)}`] : []
    case 'api_token.create':
      return [`Can do: ${scopeName(String(d.scope) as TokenScope)}`, `Works for ${count(d.days, 'day')}`]
    case 'api_token.revoke':
      return d.owner && d.owner !== e.actor ? [`It belonged to ${String(d.owner)}`] : []
    case 'agent.cloned':
      return [`Heard from ${Array.isArray(d.addresses) ? d.addresses.join(' and ') : ''}; both must be approved again`]
    case 'agent.approve':
      return [...(d.address ? [`From ${String(d.address)}`] : []), ...(d.replaced ? ['It replaced the one before'] : [])]
    case 'agent.enroll':
      return [`Token: ${String(d.token)}`, ...(d.new_host === true ? ['As a new host'] : []), ...(d.replaced ? ['It replaced the one before'] : [])]
    case 'agent_token.create':
      return [`For ${count(d.max_uses, 'server')}`, `Works for ${count(d.hours, 'hour')}`]
    case 'hosts.clone':
      return [`Copy of ${String(d.from_name)}`]
    case 'hosts.nagios_import':
      return [`${count(d.hosts, 'new host')} and ${count(d.services, 'new service')}`]
    case 'hosts.bulk_edit':
      return [`${count(d.changed, 'host')} changed`, ...bulkText(e, d)]
    case 'tags.host.set':
    case 'tags.folder.set': {
      const group = d.group ? String(d.group) : named(e, 'tag_group', d.group_id)
      return [d.choice ? `${group}: ${String(d.choice)}` : `${group}: cleared`, ...(d.accepted === true ? ['As Sentinel guessed'] : [])]
    }
    case 'tags.host.dismiss':
      return [named(e, 'tag_group', d.group_id)]
    case 'tags.group.create':
    case 'tags.group.update':
      return [`Choices: ${valueText(d.choices)}`, ...(d.hidden === true ? ['Hidden'] : [])]
    case 'own_credential.device':
      return [...(d.to ? [`At ${String(d.to)}`] : []), ...(d.fingerprint ? [String(d.fingerprint)] : [])]
    case 'own_credential.test':
    case 'credential.test':
      return [...(d.to ? [`To ${String(d.to)}`] : []), ...(d.error ? [String(d.error)] : [])]
    case 'tools.ping':
    case 'tools.traceroute':
    case 'tools.mtr':
    case 'tools.dns':
    case 'tools.ports':
    case 'tools.certificate':
      return [...(d.to ? [`To ${String(d.to)}`] : []), ...(d.sign_in === 'own' ? ['With their own credential'] : []), ...(d.why ? [String(d.why)] : [])]
    case 'problem.acknowledge':
    case 'problem.unacknowledge':
    case 'problem.comment':
    case 'problem.close':
    case 'problem.severity':
    case 'problem.suppress':
    case 'problem.unsuppress':
    case 'problem.ticket':
      return [
        ...(d.severity ? [`Now ${String(d.severity)}`] : []),
        ...(d.until ? [`Until ${String(d.until)}`] : []),
        ...(d.ticket ? [`Ticket ${String(d.ticket)}`] : []),
        ...(d.note ? [String(d.note)] : []),
      ]
    case 'downtime.create':
    case 'downtime.update':
      return [`From ${String(d.from)}`, `Until ${String(d.until)}`, String(d.reason)]
    case 'downtime_series.create':
    case 'downtime_series.update':
      return [String(d.when), String(d.reason)]
    case 'downtime_series.skip':
    case 'downtime_series.unskip':
      return [String(d.day), String(d.reason)]
    case 'downtime_series.end':
    case 'downtime.end':
      return [String(d.reason)]
    case 'pending_change.add':
      return []
    case 'pending_change.activate':
      return [count(d.changes, 'change'), `Left by ${valueText(d.from)}`]
    case 'pending_change.discard':
      return [`Left by ${valueText(d.from)}`]
    case 'config_version.restore':
    case 'config_version.import':
      return [count(d.changes, 'change'), ...(Array.isArray(d.kept) ? d.kept.map((k) => `Stayed: ${String(k)}`) : [])]
    case 'audit.export':
      return [count(d.entries, 'entry', 'entries')]
    case 'security.breached_list_loaded':
      return [`${String(d.added)} added, ${String(d.skipped)} skipped`]
    case 'secrets.key_mismatch':
      return ['The key that was loaded is not the one the stored secrets need']
    // The object says it all.
    case 'auth.passkey_added':
    case 'auth.passkey_removed':
    case 'auth.session_ended':
    case 'invitation.accept':
    case 'tags.group.delete':
    case 'secrets.key_registered':
      return []
  }
  if (e.outcome !== 'success' && reason.length > 0) return reason
  return Object.entries(d)
    .filter(([k, v]) => !['change_id', 'before', 'after', 'host', 'username'].includes(k) && v !== null)
    .map(([k, v]) => `${sentence(plain(k))}: ${valueText(v)}`)
}

function bulkText(e: AuditEntry, d: Obj): string[] {
  const list = (v: unknown) => (Array.isArray(v) ? v.filter(isObject) : [])
  return [
    ...(d.folder_id ? [`Folder: ${named(e, 'folder', d.folder_id)}`] : []),
    ...list(d.tags).map((t) => `${named(e, 'tag_group', t.group_id)}: ${t.choice_id ? choiceText(e, t) : 'cleared'}`),
    ...list(d.set_labels).map((l) => `Label ${String(l.key)}:${String(l.value)}`),
    ...(Array.isArray(d.remove_labels) ? d.remove_labels.map((k) => `Label ${String(k)} removed`) : []),
    ...list(d.settings).map((s) => `${settingName(String(s.key))}: ${s.value === null || s.value === undefined ? 'inherited' : settingText(String(s.key), s.value)}`),
  ]
}

const sentence = (s: string) => s.charAt(0).toUpperCase() + s.slice(1)

function changeText(c: Change): string {
  if (c.secret) return `${c.name} ${c.before === 'nothing' ? 'set' : c.after === 'nothing' ? 'removed' : 'changed'}`
  return `${c.name}: ${c.before} → ${c.after}`
}

/** One line for the table. */
export function detailText(e: AuditEntry): string {
  const all = lines(e)
  return all.slice(0, 2).join(' · ') + (all.length > 2 ? ` · ${all.length - 2} more` : '')
}

/** What an entry says besides its object, line by line. */
export function lines(e: AuditEntry): string[] {
  const changed = changes(e)
  const verb = e.diff.length > 0 ? e.action.split('.').at(-1) : undefined
  // The setting is the object, so only its value is left to say.
  if (e.target_type?.endsWith('setting') && changed[0]) {
    const [c] = changed
    if (c.secret || c.before === 'hidden' || c.after === 'hidden') return [verb === 'create' ? 'Set' : verb === 'delete' ? 'Removed' : 'Changed']
    return [verb === 'create' ? c.after : verb === 'delete' ? `Was ${c.before}` : `${c.before} → ${c.after}`]
  }
  if (e.action === 'user_access.create') return changed.map((c) => (c.name === 'where' ? sentence(c.after) : c.after))
  if (e.action === 'rule.create' || e.action === 'rule.delete') {
    const say = (name: string) => changed.filter((c) => c.name === name).map((c) => (verb === 'create' ? c.after : c.before))
    const only = (name: string, words: string) => say(name).filter((t) => t !== 'nothing').map((t) => `${words} ${t}`)
    return [...say('settings'), ...only('applies to', 'On'), ...only('host name', 'Hosts named'), ...only('check name', 'Checks named'), ...only('types of check', 'Checks of the type')]
  }
  if (verb === 'create' || verb === 'delete') return []
  if (e.target_type === 'rule_set') return ['New order']
  if (changed.length === 0) return notes(e)
  return changed.map((c) => (e.target_type === 'user' && c.name === 'turned off' ? (c.after === 'yes' ? 'Turned off' : 'Turned on again') : changeText(c)))
}

