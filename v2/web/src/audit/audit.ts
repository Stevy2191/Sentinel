import { anySettingName, settingKey } from './details'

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
  /** Names of the ids in `detail` and `diff`, as they were then: "folder:6". */
  names?: Record<string, string>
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
  alert_action: 'alert action',
  alert_template: 'alert message',
  alert_channel: 'alert channel',
  on_call: 'on-call rotation',
  on_call_cover: 'on-call cover',
  webhook: 'webhook',
  report: 'report',
  report_setup: 'saved report',
  follow_up: 'follow-up',
  credential: 'credential',
  service_desk: 'service desk',
  user_media: 'media',
  user_access: 'access',
  help_article: 'Help article',
  api_token: 'API token',
  agent_token: 'install token',
  host_setting: 'host setting',
  folder_setting: 'folder setting',
  host_group: 'host group',
  host_bulk_edit: 'several hosts',
  rule_set: 'order of rules',
  tag_group: 'tag group',
  custom_field: 'custom field',
  front_panel: 'front panel',
  device_profile: 'device profile',
  mib: 'MIB file',
  circuit: 'circuit',
  detection_policy: 'detection policy',
  subnet: 'subnet',
  auto_add_rule: 'rule that adds hosts',
  wall_jacks: 'wall jack',
  outside_service: 'outside service',
  config_rule: 'configuration rule',
  redundancy_group: 'redundancy group',
  microsoft_group: 'Microsoft group',
  directory_group: 'Active Directory group',
}

const words = (s: string) => OBJECTS[s] ?? s.replaceAll('_', ' ')

const VERBS: Record<string, string> = { create: 'Added', update: 'Changed', delete: 'Deleted', revoke: 'Revoked' }

const ACTIONS: Record<string, string> = {
  'auth.password': 'Password accepted',
  'auth.mfa': 'Second step passed',
  'auth.passkey_sign_in': 'Signed in with a passkey',
  'auth.microsoft': 'Signed in with Microsoft',
  'auth.directory_out': 'Lost access',
  'auth.sign_out': 'Signed out',
  'auth.sign_out_everywhere': 'Signed out everywhere',
  'auth.sign_out_others': 'Signed out other devices',
  'auth.session_ended': 'Ended a session',
  'auth.lockout': 'Locked out',
  'auth.address_blocked': 'Blocked an address from signing in',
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
  'agent.enroll': 'Let in by an install token: the agent of',
  'agent.approve': 'Approved the agent of',
  'agent.revoke': 'Removed the agent of',
  'agent.update': 'Updated the agent of',
  'agent.new_key': 'Asked for a new key from the agent of',
  'agent.cloned': 'Found one agent on two machines:',
  'hosts.clone': 'Cloned a host',
  'hosts.bulk_edit': 'Changed several hosts',
  'hosts.nagios_import': 'Imported from Nagios',
  'hosts.export': 'Exported hosts',
  'host_bulk_edit.update': 'Changed several hosts',
  'labels.host.set': 'Set labels',
  'custom_fields.host.set': 'Filled in custom fields',
  'tags.host.set': 'Changed a tag',
  'tags.folder.set': 'Changed a tag',
  'tags.host.dismiss': 'Dismissed a tag guess',
  'tags.group.create': 'Added tag group',
  'tags.group.update': 'Changed tag group',
  'tags.group.delete': 'Deleted tag group',
  'tags.reset': 'Reset the built-in tags',
  'port.update': 'Changed what a port is for:',
  'map.edit': 'Edited the network map of',
  'map.tidy': 'Tidied up the network map of',
  'map.undo_tidy': 'Undid tidying up the network map of',
  'credential.test': 'Tried a credential on',
  'own_credential.create': 'Added a credential of their own',
  'own_credential.update': 'Changed a credential of their own',
  'own_credential.delete': 'Deleted a credential of their own',
  'own_credential.test': 'Tried a credential of their own on',
  'own_credential.device': 'Allowed a credential of their own on',
  'own_credential.copy': 'Used a credential of their own to back up',
  'ssh.key_changed': 'Found another SSH key on',
  'ssh.key_accepted': 'Accepted the new SSH key of',
  'configuration.secrets_shown': 'Looked at the secrets in the configuration of',
  'mib.add': 'Added MIB files',
  'device_profile.test': 'Tried a device profile on',
  'credential.detect': 'Looked for a device to add to',
  'device.offers_ignore': 'Ignored what a device offers',
  'device.offers_restore': 'Stopped ignoring what a device offers',
  'scan.start': 'Started scan',
  'scan.stop': 'Stopped scan',
  'virtualization.ignore': 'Ignored machines',
  'virtualization.restore': 'Stopped ignoring machines',
  'virtualization.same': 'Said whether it is a host',
  'discovery.ignore': 'Ignored what was found at',
  'discovery.remove': 'Removed from the discovery inbox:',
  'discovery.restore': 'Stopped ignoring what was found at',
  'place.set': 'Said that Sentinel is plugged into',
  'place.forget': 'Let Sentinel find out where it is plugged in',
  'site.first': 'Named the first device at its site:',
  'site.not_first': 'No longer the first device at its site:',
  'tools.ping': 'Pinged',
  'tools.traceroute': 'Ran a traceroute',
  'tools.mtr': 'Ran MTR',
  'tools.dns': 'Looked up in DNS',
  'tools.ports': 'Checked ports',
  'tools.certificate': 'Checked a certificate',
  'snmp_checks.look': 'Looked for values of a MIB on',
  'tools.snmp': 'Asked over SNMP',
  'problem.acknowledge': 'Acknowledged',
  'problem.unacknowledge': 'Gave back',
  'problem.comment': 'Commented on',
  'problem.close': 'Closed by hand',
  'problem.severity': 'Changed the severity of',
  'problem.suppress': 'Suppressed',
  'problem.unsuppress': 'Ended the suppression of',
  'problem.ticket': 'Changed the ticket of',
  'downtime.create': 'Planned downtime for',
  'downtime.update': 'Changed the downtime of',
  'downtime.end': 'Ended the downtime of',
  'downtime_series.create': 'Planned recurring downtime for',
  'downtime_series.update': 'Changed the recurring downtime of',
  'downtime_series.end': 'Ended the recurring downtime of',
  'downtime_series.skip': 'Skipped one recurring downtime of',
  'downtime_series.unskip': 'Took back a skipped downtime of',
  'setup.admin_create': 'Made the first administrator',
  // A server setting always has a value; the first change stores one.
  'setting.create': 'Changed setting',
  'setting.delete': 'Reset setting',
  'setup.finish': 'Finished setup',
  'secrets.key_registered': 'Registered the secrets key',
  'secrets.key_mismatch': 'Wrong secrets key',
  'security.breached_list_loaded': 'Loaded the breached password list',
  'sentinel.update': 'Updated Sentinel',
  'backup.create': 'Made a backup',
  'backup.download': 'Downloaded a backup',
  'backup.upload': 'Uploaded a backup',
  'backup.key_saved': 'Saved the backup key',
  'backup.restore_started': 'Started restoring a backup',
  'backup.restore': 'Restored a backup',
  'audit.export': 'Downloaded the audit log',
  'assistant.add': 'Connected the AI assistant',
  'assistant.connect': 'Connected again the AI assistant',
  'assistant.signed_out': 'Signed out the AI assistant',
  'assistant.change': 'Changed what an AI assistant may do:',
  'assistant.shut_out': 'Shut out the AI assistant',
  'assistant.let_in': 'Let in the AI assistant',
  'assistant.new_key': 'Gave a new key to the AI assistant',
  'assistant.remove': 'Removed the AI assistant',
  'assistant.read': 'Looked at',
  'assistant.test': 'Tested',
  'assistant.propose': 'Proposed',
  'assistant.withdraw': 'Took back the proposal',
  'assistant.refused': 'Was refused',
  'assistant.approve': 'Said yes to an AI assistant:',
  'assistant.reject': 'Said no to an AI assistant:',
  'pending_change.add': 'Left a change for review',
  'pending_change.activate': 'Activated changes',
  'pending_change.discard': 'Discarded a change',
  'config_version.restore': 'Went back to an earlier version',
  'config_version.import': 'Imported a configuration file',
}

/** What was tried, for what did not work out. */
const TRIED: Record<string, string> = {
  'auth.password': 'Password',
  'auth.mfa': 'Second step',
  'auth.passkey_sign_in': 'Sign-in with a passkey',
  'auth.microsoft': 'Sign-in with Microsoft',
  'setup.admin_create': 'First administrator',
}

/** "Changed host", "Password accepted". */
export function actionText(e: Pick<AuditEntry, 'action'> & Partial<Pick<AuditEntry, 'outcome'>>): string {
  const known = ((e.outcome ?? 'success') === 'success' ? undefined : TRIED[e.action]) ?? ACTIONS[e.action]
  if (known) return known
  const parts = e.action.split('.')
  const verb = VERBS[parts.at(-1) ?? '']
  return verb && parts.length === 2 ? `${verb} ${words(parts[0] ?? '')}` : e.action.replaceAll(/[._]/g, ' ')
}

export const OUTCOMES = { success: null, failure: 'Failed', denied: 'Refused' } as const

/** The kinds of rules, as the Thresholds and settings page calls them. */
const RULE_SETS: Record<string, string> = {
  'checking.intervals': 'Intervals and attempts',
  'thresholds.device': 'Processor, memory, storage and sensors',
  'checking.agent': 'Agent reporting',
  'general.time_zone': 'Time zone',
  'access.web_link': 'Device web page',
  'general.runbook': 'Runbook',
  'access.snmp': 'SNMP',
  'access.ssh': 'SSH',
  'access.config': 'Configuration backup',
}

export function objectText(e: AuditEntry): string {
  if (e.target_type === 'setting') return anySettingName(e.target_id ?? '')
  if (e.target_type?.endsWith('_setting')) {
    const key = settingKey(e)
    // "check.max_attempts on Servers"
    const on = e.target_name?.startsWith(`${key} on `) ? e.target_name.slice(key.length) : ''
    return anySettingName(key) + on
  }
  if (e.target_type === 'rule' || e.target_type === 'rule_set') {
    const key = e.target_type === 'rule' ? (e.target_name ?? '') : (e.target_id ?? '')
    return RULE_SETS[key] ?? (key || `rule ${e.target_id ?? ''}`)
  }
  if (/^downtime(_series)?\./.test(e.action) && Array.isArray(e.detail?.about)) return e.detail.about.join(', ')
  if (e.action.startsWith('problem.')) {
    const n = Array.isArray(e.detail?.problems) ? e.detail.problems.length : 0
    return e.detail?.about ? String(e.detail.about) : `${n} problems`
  }
  if (e.action.startsWith('assistant.')) return String(e.detail?.title ?? e.detail?.request ?? e.detail?.name ?? '—')
  if (e.target_id === 'built-ins') return 'Built-in tags'
  if (e.target_name) return e.target_name
  if (!e.target_type) return '—'
  return e.target_id ? `${words(e.target_type)} ${e.target_id}` : words(e.target_type)
}

export const PROBLEMS: Record<string, string> = {
  gap: 'an entry before it is missing',
  link: 'it does not follow the entry before it, so an earlier one was rewritten',
  hash: 'it was changed after it was written',
}
