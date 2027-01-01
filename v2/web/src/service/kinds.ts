// The checks a service can be, and their settings, in the order the form
// shows them. Keep in step with crates/sentinel-server/src/probes.rs and
// push.rs, which decide what is valid; defaults here are only shown.

export type Kind = 'icmp' | 'tcp' | 'http' | 'tls' | 'dns' | 'domain' | 'push' | 'snmp' | 'date' | 'group' | 'moved' | 'latency' | 'vendor' | 'config' | 'agent' | 'media' | 'virt' | 'self'

export interface FieldDef {
  key: string
  label: string
  /** `lines`: a list, one on each line. `headers`: "Name: value" lines. */
  type: 'text' | 'number' | 'switch' | 'select' | 'lines' | 'headers' | 'area' | 'circuit'
  required?: boolean
  /** What an empty field means. */
  standard?: string | number | boolean
  unit?: string
  about?: string
  example?: string
  options?: Array<{ value: string; label: string }>
  advanced?: boolean
  /** Only when another setting has one of these values. */
  when?: { key: string; is?: string[] }
  /** It decides when the check warns, on this measurement. */
  limit?: { level: 'warn' | 'crit'; metric: string; below?: boolean }
}

export interface SecretDef {
  key: string
  label: string
  area?: boolean
  when: { key: string; is?: string[] }
}

export interface KindDef {
  kind: Kind
  name: string
  /** What it finds out, in a few words. */
  about: string
  article: string
  fields: FieldDef[]
  secrets?: SecretDef[]
}

const slow = (metric: string): FieldDef[] => [
  { key: 'warn_ms', label: 'Warning when slower than', type: 'number', unit: 'ms', limit: { level: 'warn', metric } },
  { key: 'crit_ms', label: 'Critical when slower than', type: 'number', unit: 'ms', limit: { level: 'crit', metric } },
]

const days = (crit: number): FieldDef[] => [
  { key: 'warn_days', label: 'Warning when fewer days left than', type: 'number', unit: 'days', standard: 30, limit: { level: 'warn', metric: 'days_left', below: true } },
  { key: 'crit_days', label: 'Critical when fewer days left than', type: 'number', unit: 'days', standard: crit, limit: { level: 'crit', metric: 'days_left', below: true } },
]

/** Limits of a number that someone chose. */
const value = (before = ''): FieldDef[] => [
  { key: `${before}warn_high`, label: 'Warning from this value up', type: 'number', limit: { level: 'warn', metric: 'value' } },
  { key: `${before}crit_high`, label: 'Critical from this value up', type: 'number', limit: { level: 'crit', metric: 'value' } },
  { key: `${before}warn_low`, label: 'Warning from this value down', type: 'number', limit: { level: 'warn', metric: 'value', below: true } },
  { key: `${before}crit_low`, label: 'Critical from this value down', type: 'number', limit: { level: 'crit', metric: 'value', below: true } },
]

export const LATENCY: KindDef = {
  kind: 'latency',
  name: 'Latency',
  about: '20 pings a minute, all day: how fast it answers, how steady, and when packets get lost.',
  article: 'latency',
  fields: [
    { key: 'target', label: 'Ping another address', type: 'text', example: '198.51.100.1', about: 'Empty: the host itself.' },
    { key: 'circuit', label: 'Shows this circuit', type: 'circuit' },
    { key: 'warn_loss_pct', label: 'Warning at a loss of', type: 'number', unit: '%', standard: 10, limit: { level: 'warn', metric: 'loss' } },
    { key: 'crit_loss_pct', label: 'Critical at a loss of', type: 'number', unit: '%', standard: 50, limit: { level: 'crit', metric: 'loss' } },
    { key: 'warn_rtt_ms', label: 'Warning when slower than', type: 'number', unit: 'ms', standard: 100, limit: { level: 'warn', metric: 'rtt_median' } },
    { key: 'crit_rtt_ms', label: 'Critical when slower than', type: 'number', unit: 'ms', standard: 500, limit: { level: 'crit', metric: 'rtt_median' } },
  ],
}

export const KINDS: KindDef[] = [
  {
    kind: 'icmp',
    name: 'Ping',
    about: 'Does it answer, how fast, and does it lose packets?',
    article: 'ping-and-port-checks',
    fields: [
      { key: 'warn_rtt_ms', label: 'Warning when slower than', type: 'number', unit: 'ms', standard: 100, limit: { level: 'warn', metric: 'rtt_avg' } },
      { key: 'crit_rtt_ms', label: 'Critical when slower than', type: 'number', unit: 'ms', standard: 500, limit: { level: 'crit', metric: 'rtt_avg' } },
      { key: 'warn_loss_pct', label: 'Warning at a loss of', type: 'number', unit: '%', standard: 20, limit: { level: 'warn', metric: 'loss' } },
      { key: 'crit_loss_pct', label: 'Critical at a loss of', type: 'number', unit: '%', standard: 60, limit: { level: 'crit', metric: 'loss' } },
      { key: 'count', label: 'Pings per check', type: 'number', standard: 5, advanced: true },
      { key: 'timeout_ms', label: 'Wait for each answer', type: 'number', unit: 'ms', standard: 1000, advanced: true },
    ],
  },
  LATENCY,
  {
    kind: 'tcp',
    name: 'Port',
    about: 'Does a program answer on a TCP port?',
    article: 'ping-and-port-checks',
    fields: [
      { key: 'port', label: 'Port', type: 'number', required: true, example: '22' },
      ...slow('connect_time'),
      { key: 'tls', label: 'Encrypted (TLS)', type: 'switch', standard: false, advanced: true },
      { key: 'tls_verify', label: 'Check its certificate', type: 'switch', standard: true, advanced: true, when: { key: 'tls', is: ['true'] } },
      { key: 'server_name', label: 'Name on the certificate', type: 'text', advanced: true, about: 'The host’s DNS name when empty.', when: { key: 'tls', is: ['true'] } },
      { key: 'send', label: 'Send this text', type: 'text', advanced: true },
      { key: 'expect', label: 'The answer must contain', type: 'text', advanced: true, example: '220' },
    ],
  },
  {
    kind: 'http',
    name: 'Website',
    about: 'Does a page load, with the right content and in time?',
    article: 'website-checks',
    fields: [
      { key: 'url', label: 'Address', type: 'text', required: true, example: 'https://www.example.org/', about: 'Or a path on this host, such as /health.' },
      ...slow('response_time'),
      { key: 'keyword', label: 'The page must contain', type: 'text' },
      { key: 'auth', label: 'Sign in with', type: 'select', standard: 'none', options: [{ value: 'none', label: 'nothing' }, { value: 'basic', label: 'user name and password' }, { value: 'bearer', label: 'a token' }], advanced: true },
      { key: 'username', label: 'User name', type: 'text', required: true, advanced: true, when: { key: 'auth', is: ['basic'] } },
      { key: 'keyword_absent', label: 'The page must not contain', type: 'text', advanced: true },
      { key: 'status_codes', label: 'Good answers', type: 'text', standard: '200-399', example: '200-299,301', advanced: true },
      { key: 'json_path', label: 'JSON value to look at', type: 'text', example: 'status.database', advanced: true },
      { key: 'json_equals', label: 'It must be', type: 'text', example: 'ok', advanced: true },
      { key: 'value_pattern', label: 'Or a number on the page (regular expression)', type: 'text', example: 'Visitors: ([0-9,]+)', about: 'The part in parentheses is the number.', advanced: true },
      { key: 'value_unit', label: 'Unit of that number', type: 'text', example: 'jobs', advanced: true },
      ...value('value_').map((f) => ({ ...f, advanced: true })),
      { key: 'method', label: 'Method', type: 'select', standard: 'GET', options: ['GET', 'HEAD', 'POST', 'PUT', 'PATCH', 'DELETE', 'OPTIONS'].map((m) => ({ value: m, label: m })), advanced: true },
      { key: 'headers', label: 'Extra headers', type: 'headers', example: 'Accept: application/json', about: 'One on each line. Not for passwords or tokens: use Sign in with.', advanced: true },
      { key: 'body', label: 'Body to send', type: 'area', advanced: true },
      { key: 'follow_redirects', label: 'Follow redirects', type: 'switch', standard: true, advanced: true },
      { key: 'tls_verify', label: 'Check its certificate', type: 'switch', standard: true, advanced: true },
      { key: 'client_cert', label: 'Client certificate (PEM)', type: 'area', advanced: true },
    ],
    secrets: [
      { key: 'password', label: 'Password', when: { key: 'auth', is: ['basic'] } },
      { key: 'token', label: 'Token', when: { key: 'auth', is: ['bearer'] } },
      { key: 'client_key', label: 'Key of the client certificate (PEM)', area: true, when: { key: 'client_cert' } },
    ],
  },
  {
    kind: 'tls',
    name: 'Certificate',
    about: 'Is the TLS certificate valid, and for how long?',
    article: 'certificate-checks',
    fields: [
      { key: 'port', label: 'Port', type: 'number', standard: 443 },
      { key: 'server_name', label: 'Name to check', type: 'text', about: 'The host’s DNS name when empty.' },
      ...days(14),
      { key: 'check_chain', label: 'It must be trusted', type: 'switch', standard: true, about: 'Turn off for devices with a certificate of their own making. Its end date is still watched.' },
    ],
  },
  {
    kind: 'dns',
    name: 'DNS',
    about: 'Does a name resolve, to the right values?',
    article: 'dns-checks',
    fields: [
      { key: 'name', label: 'Name to look up', type: 'text', example: 'www.example.org', about: 'The host’s DNS name when empty.' },
      { key: 'type', label: 'Record', type: 'select', standard: 'A', options: ['A', 'AAAA', 'CNAME', 'MX', 'TXT', 'NS', 'SOA', 'PTR', 'SRV'].map((m) => ({ value: m, label: m })) },
      { key: 'expect', label: 'The answer must have', type: 'lines', example: '10.20.0.2', about: 'One value on each line. Any answer is fine when empty.' },
      { key: 'server', label: 'Ask this server', type: 'text', example: '10.20.0.2', about: 'The Sentinel server’s own DNS when empty.' },
      { key: 'expect_only', label: 'And nothing else', type: 'switch', standard: false, advanced: true },
      { key: 'check_serials', label: 'All name servers must have the same serial', type: 'switch', standard: false, advanced: true, when: { key: 'type', is: ['SOA'] } },
      ...slow('response_time').map((f) => ({ ...f, advanced: true })),
    ],
  },
  {
    kind: 'domain',
    name: 'Domain expiry',
    about: 'How long is a domain name still registered?',
    article: 'domain-expiry',
    fields: [{ key: 'domain', label: 'Domain', type: 'text', example: 'example.org', about: 'From the host’s DNS name when empty.' }, ...days(7)],
  },
  {
    kind: 'vendor',
    name: 'Vendor status',
    about: 'What does the status page of a vendor say about its service?',
    article: 'outside-services',
    fields: [
      { key: 'url', label: 'Status feed', type: 'text', required: true, example: 'https://status.example.org/api/v2/summary.json', about: 'JSON, RSS or Atom.' },
      { key: 'parts', label: 'Only these parts', type: 'lines', example: 'Meetings', about: 'One on each line. All of them when empty. In a feed of notices: only notices with one of these words.' },
      { key: 'edition', label: 'Edition', type: 'select', standard: '', options: [{ value: '', label: 'All' }, { value: 'commercial', label: 'Commercial' }, { value: 'government', label: 'Government' }], about: 'Only Webex has these.', advanced: true },
      { key: 'regions', label: 'Only these regions', type: 'lines', example: 'N. America (West)', about: 'As Webex writes them, one on each line. All of them when empty.', advanced: true },
    ],
  },
  {
    kind: 'push',
    name: 'Push',
    about: 'Did a job, such as a backup, report in on time?',
    article: 'push-checks',
    fields: [
      { key: 'period_seconds', label: 'The job runs every', type: 'number', unit: 'seconds', standard: 3600, about: '86400 is a day.' },
      { key: 'grace_seconds', label: 'It may be late by', type: 'number', unit: 'seconds', standard: 300 },
      { key: 'unit', label: 'Unit of the value it sends', type: 'text', example: 'GB', advanced: true },
    ],
  },
]

/** A part of Sentinel. The server adds these to its own host; nobody else can. */
const SELF: KindDef = { kind: 'self', name: 'Part of Sentinel', about: 'Sentinel checks this part of itself every minute.', article: 'system-health', fields: [] }

/** Read from a device, with others of its host in one go. What it is about cannot be changed. */
export const SNMP: KindDef = { kind: 'snmp', name: 'SNMP', about: 'Sentinel reads this from the device over SNMP.', article: 'check-scheduling', fields: [] }

/** One value of a device that a person chose, by its OID. */
export const SNMP_VALUE: KindDef = {
  kind: 'snmp',
  name: 'SNMP value',
  about: 'Is one value of a device as it should be?',
  article: 'snmp-values',
  fields: [
    { key: 'oid', label: 'OID or name', type: 'text', required: true, example: '1.3.6.1.2.1.1.3.0', about: 'A name works when its MIB file is in Sentinel, such as sysUpTime.0.' },
    { key: 'unit', label: 'Unit', type: 'text', example: '°C' },
    ...value(),
    { key: 'expect', label: 'Or the text it should be', type: 'text', example: 'normal', about: 'Critical when it is not. Leave the limits empty then.' },
    { key: 'compare', label: 'The value must', type: 'select', standard: 'contains', when: { key: 'expect' }, options: [
      { value: 'contains', label: 'contain this text' },
      { value: 'contains_not', label: 'not contain it' },
      { value: 'is', label: 'be exactly this' },
      { value: 'is_not', label: 'not be this' },
      { value: 'matches', label: 'match this regular expression' },
      { value: 'matches_not', label: 'not match it' },
    ] },
    { key: 'any_case', label: 'Capitals make no difference', type: 'switch', standard: false, when: { key: 'expect' } },
    { key: 'scale', label: 'Multiply by', type: 'number', standard: 1, example: '0.1', about: '0.1 turns 235 into 23.5.', advanced: true },
    { key: 'per_second', label: 'It is a counter: show how much it goes up per second', type: 'switch', standard: false, advanced: true },
  ],
}

/** Whether a person chose what a check over SNMP reads. */
export const isValue = (kind: string, params: Record<string, unknown> = {}) => kind === 'snmp' && params.part === 'value'

/** A reminder before a date in a custom field, which adds and removes it. */
const DATE: KindDef = { kind: 'date', name: 'Reminder', about: 'How long until a date in a custom field?', article: 'custom-fields', fields: [
  { key: 'warn_days', label: 'Warning, days before', type: 'number', unit: 'days', limit: { level: 'warn', metric: 'days_left', below: true } },
  { key: 'high_days', label: 'High, days before', type: 'number', unit: 'days', limit: { level: 'crit', metric: 'days_left', below: true } },
] }

/** How a redundancy group is; it is changed on the page of its site. */
const GROUP: KindDef = { kind: 'group', name: 'Redundancy', about: 'Is everything that backs each other up still there?', article: 'redundancy', fields: [] }

/** That servers of one site run at another. */
const MOVED: KindDef = { kind: 'moved', name: 'Runs elsewhere', about: 'Do servers of this site run at another one?', article: 'running-at-another-site', fields: [] }

/** About the copies of a device's configuration. */
const CONFIG: KindDef = { kind: 'config', name: 'Configuration', about: 'Sentinel looks at this each time it copies the configuration.', article: 'config-backup', fields: [] }

/** What the agent on the host says. */
const REPORTS: KindDef = { kind: 'agent', name: 'Agent', about: 'Does the Sentinel agent on this host report?', article: 'install-the-agent', fields: [] }
const AGENT: KindDef = { ...REPORTS, about: 'The Sentinel agent on this host reports this.', article: 'server-checks' }
const FILE: KindDef = { ...REPORTS, name: 'File or folder', about: 'Is it there, how old, how big, how many files?', article: 'files-and-folders' }
const JOB: KindDef = { ...REPORTS, name: 'Scheduled job', about: 'Did it run, and did it work?', article: 'scheduled-jobs' }

/** What a media server says. The first one has its address and key. */
const MEDIA: KindDef = { kind: 'media', name: 'Media server', about: 'The media server says this.', article: 'media-servers', fields: [] }
const MEDIA_ANSWERS: KindDef = {
  ...MEDIA,
  about: 'Does the media server answer, and does the key still work?',
  fields: [
    { key: 'url', label: 'Address', type: 'text', required: true, example: 'https://media.example.org' },
    { key: 'tls_verify', label: 'Check its certificate', type: 'switch', standard: true, advanced: true },
  ],
  secrets: [{ key: 'token', label: 'API key', when: { key: 'url' } }],
}

/** What a hypervisor says. The first one has its address and token. */
const VIRT: KindDef = { kind: 'virt', name: 'Hypervisor', about: 'The hypervisor says this.', article: 'virtualization', fields: [] }
const VIRT_ANSWERS: KindDef = {
  ...VIRT,
  about: 'Does the hypervisor answer, and does the token still work?',
  fields: [
    { key: 'url', label: 'Address', type: 'text', required: true, example: 'https://pve-01.example.org:8006' },
    { key: 'token_id', label: 'Token ID', type: 'text', required: true, example: 'sentinel@pve!monitoring' },
    { key: 'fingerprint', label: 'Fingerprint of its certificate', type: 'text', about: 'SHA-256, as Proxmox shows it. Empty when somebody vouches for the certificate. After a change, enter the secret again.' },
  ],
  secrets: [{ key: 'token', label: 'Secret', when: { key: 'url' } }],
}

interface Kinded {
  kind: string
  params: Record<string, unknown>
}

const reports = (s: Kinded) => s.kind === 'agent' && s.params.part === 'reports'

/** A file or folder that the agent looks at. */
export const isFile = (s: Kinded) => s.kind === 'agent' && s.params.part === 'file'
const PROGRAM: KindDef = { ...REPORTS, name: 'Program', about: 'Does it run, and what does it use?', article: 'programs' }
export const isProgram = (s: Kinded) => s.kind === 'agent' && s.params.part === 'program'
const LOG: KindDef = { ...REPORTS, name: 'Log file', about: 'Did a line with certain words appear?', article: 'log-files' }
export const isLog = (s: Kinded) => s.kind === 'agent' && s.params.part === 'log'
export const isJob = (s: Kinded) => s.kind === 'agent' && s.params.part === 'job'

/** Sentinel adds these itself, so nobody edits or deletes them. */
export const isAutomatic = (s: Kinded) => ['date', 'group', 'moved', 'config'].includes(s.kind) || reports(s)

/** What it usually is, for a check that says which way traffic goes. */
export const usualOf = (s: Kinded) => (s.kind === 'snmp' && typeof s.params.usual === 'string' ? s.params.usual : null)

/** Whether it has numbers to draw. */
export const isMeasured = (s: Kinded) => !['self', 'group', 'moved', 'config', 'vendor'].includes(s.kind) && !reports(s) && !isJob(s) && usualOf(s) === null

export const kindDef = (kind: string, params: Record<string, unknown> = {}) => (isValue(kind, params) ? SNMP_VALUE : kind === 'self' ? SELF : kind === 'snmp' ? SNMP : kind === 'date' ? DATE : kind === 'group' ? GROUP : kind === 'moved' ? MOVED : kind === 'config' ? CONFIG : kind === 'agent' ? (reports({ kind, params }) ? REPORTS : isFile({ kind, params }) ? FILE : isJob({ kind, params }) ? JOB : isProgram({ kind, params }) ? PROGRAM : isLog({ kind, params }) ? LOG : AGENT) : kind === 'media' ? (params.part === 'answers' ? MEDIA_ANSWERS : MEDIA) : kind === 'virt' ? (params.part === 'answers' ? VIRT_ANSWERS : VIRT) : KINDS.find((k) => k.kind === kind))

/** Typed values; switches are "true" or "false". Empty takes the default. */
export type ParamDraft = Record<string, string>

export function paramsToDraft(def: KindDef, params: Record<string, unknown>): ParamDraft {
  const draft: ParamDraft = {}
  for (const f of def.fields) {
    const v = params[f.key]
    if (v === undefined || v === null) continue
    if (Array.isArray(v)) draft[f.key] = v.join('\n')
    else if (typeof v === 'object') draft[f.key] = Object.entries(v).map(([k, x]) => `${k}: ${String(x)}`).join('\n')
    else draft[f.key] = String(v)
  }
  return draft
}

/** Whether a field or secret applies, given the others. */
export function applies(def: KindDef, draft: ParamDraft, when?: { key: string; is?: string[] }): boolean {
  if (!when) return true
  const field = def.fields.find((f) => f.key === when.key)
  const value = draft[when.key] || String(field?.standard ?? '')
  return when.is ? when.is.includes(value) : value !== ''
}

/** The settings to send. What is empty or does not apply is left out, so it
 * takes the default. Numbers the server will refuse are sent as typed. */
export function draftToParams(def: KindDef, draft: ParamDraft): Record<string, unknown> {
  const params: Record<string, unknown> = def === SNMP_VALUE ? { part: 'value' } : {}
  for (const f of def.fields) {
    const text = f.type === 'area' ? (draft[f.key] ?? '') : (draft[f.key] ?? '').trim()
    if (text.trim() === '' || !applies(def, draft, f.when)) continue
    switch (f.type) {
      case 'circuit':
      case 'number':
        params[f.key] = Number.isFinite(Number(text)) ? Number(text) : text
        break
      case 'switch':
        params[f.key] = text === 'true'
        break
      case 'lines':
        params[f.key] = lines(text)
        break
      case 'headers':
        params[f.key] = Object.fromEntries(
          lines(text).map((l) => {
            const at = l.indexOf(':')
            return at < 0 ? [l, ''] : [l.slice(0, at).trim(), l.slice(at + 1).trim()]
          }),
        )
        break
      default:
        params[f.key] = text
    }
  }
  return params
}

const lines = (text: string) =>
  text
    .split('\n')
    .map((l) => l.trim())
    .filter(Boolean)

export interface Limit {
  level: 'warn' | 'crit'
  value: number
  below: boolean
}

/** When a check warns about a measurement, for its graph. */
export function limitsOf(kind: string, params: Record<string, unknown>, metric: string): Limit[] {
  return (kindDef(kind, params)?.fields ?? []).flatMap((f) => {
    const value = params[f.key] ?? f.standard
    return f.limit?.metric === metric && typeof value === 'number' ? [{ level: f.limit.level, value, below: f.limit.below ?? false }] : []
  })
}

/** A setting's value in words, and whether it is only the default. */
export function paramText(f: FieldDef, params: Record<string, unknown>): { text: string; own: boolean } {
  const set = params[f.key]
  const own = set !== undefined && set !== null
  const v = own ? set : f.standard
  const text =
    v === undefined ? 'none'
    : typeof v === 'boolean' ? (v ? 'yes' : 'no')
    : Array.isArray(v) ? v.join(', ')
    : typeof v === 'object' && v !== null ? Object.keys(v).join(', ')
    : (f.options?.find((o) => o.value === v)?.label ?? `${String(v)}${f.unit ? (f.unit === '%' ? '%' : ` ${f.unit}`) : ''}`)
  return { text, own }
}
