// Fills an empty Sentinel (scripts/demo.sh) with made-up sites, hosts and
// services through the API, the way a person would. Run directly by
// demo.sh, or by the browser tests' global setup.
import { execFileSync } from 'node:child_process'
import { createHmac } from 'node:crypto'
import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const HERE = dirname(fileURLToPath(import.meta.url))
export const STATE = join(HERE, '.state')
export const BASE_URL = `http://127.0.0.1:${process.env.SENTINEL_DEMO_PORT ?? 3199}`
/** Playwright storage state of the signed-in demo admin. */
export const ADMIN_STATE = join(STATE, 'admin.json')
/** The demo admin's sign-in details, for tests and people. */
export const DEMO_FILE = join(STATE, 'demo.json')

/** The empty server that the first-run setup test sets up. */
export const SETUP_PORT = 3198
export const SETUP_STATE = '.state-setup'

export interface Demo {
  username: string
  password: string
  totpSecret: string
  recoveryCodes: string[]
}

export const DEMO_USER = { username: 'alex', display_name: 'Alex Morgan', email: 'alex@example.org', password: 'quiet-otter-maps-the-harbor-42' }

/** RFC 6238 code for a base32 secret, as an authenticator app shows it. */
export function totp(secret: string, at = Date.now()): string {
  const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567'
  const bits = [...secret.replace(/=+$/, '')].map((c) => alphabet.indexOf(c).toString(2).padStart(5, '0')).join('')
  const key = Buffer.from((bits.match(/.{8}/g) ?? []).map((b) => parseInt(b, 2)))
  const counter = Buffer.alloc(8)
  counter.writeBigUInt64BE(BigInt(Math.floor(at / 30_000)))
  const mac = createHmac('sha1', key).update(counter).digest()
  const offset = (mac[mac.length - 1] ?? 0) & 15
  return String((mac.readUInt32BE(offset) & 0x7fffffff) % 1_000_000).padStart(6, '0')
}

/** A small API client that keeps the session cookie. */
export class Client {
  cookie = ''

  async call<T>(method: string, path: string, body?: unknown): Promise<T> {
    const res = await fetch(`${BASE_URL}/api/v2${path}`, {
      method,
      headers: { ...(this.cookie && { Cookie: this.cookie }), ...(body !== undefined && { 'Content-Type': 'application/json' }) },
      body: body === undefined ? undefined : JSON.stringify(body),
    })
    const text = await res.text()
    if (!res.ok) throw new Error(`${method} ${path}: ${res.status} ${text}`)
    for (const c of res.headers.getSetCookie()) {
      const pair = c.split(';')[0]
      if (pair?.startsWith('sentinel_session=')) this.cookie = pair
    }
    return (text ? JSON.parse(text) : undefined) as T
  }

  /** What a browser would hold after signing in as this client. */
  storageState() {
    const [name = '', value = ''] = this.cookie.split('=')
    return {
      cookies: [{ name, value, domain: '127.0.0.1', path: '/', expires: -1, httpOnly: true, secure: false, sameSite: 'Strict' as const }],
      origins: [],
    }
  }
}

// Data center has no position, on purpose.
const SITES = [
  { name: 'HQ', address: '100 Main Street', latitude: 39.7392, longitude: -104.9903, networks: ['10.20.0.0/19'] },
  { name: 'Annex', address: '12 Mill Road', latitude: 39.7613, longitude: -105.0091, networks: ['10.20.40.0/22'] },
  { name: 'Data center', address: '4 Cable Lane', networks: ['10.20.60.0/22'] },
]

type DemoService = [name: string, kind: string, params?: object]
const PING: DemoService = ['Ping', 'icmp']
const SSH: DemoService = ['SSH', 'tcp', { port: 22 }]

const HOSTS: Array<{ site: string; name: string; role?: string; kind?: string; address?: string; dns_name?: string; labels?: string[]; services: DemoService[] }> = [
  { site: 'HQ', name: 'core-sw-01', role: 'core', address: '10.20.0.2', labels: ['rack:A1', 'vendor-support:gold'], services: [PING, SSH] },
  { site: 'HQ', name: 'core-sw-02', role: 'core', address: '10.20.0.3', labels: ['rack:A2'], services: [PING, SSH] },
  { site: 'HQ', name: 'fw-hq-01', role: 'firewall', address: '10.20.0.1', services: [PING, ['Web admin', 'tcp', { port: 443, tls: true }]] },
  { site: 'HQ', name: 'ups-hq-b', role: 'UPS', address: '10.20.0.31', services: [PING] },
  { site: 'HQ', name: 'fs-02', role: 'server', address: '10.20.10.22', services: [PING, ['File sharing', 'tcp', { port: 445 }]] },
  { site: 'HQ', name: 'dc01', role: 'server', address: '10.20.10.5', services: [PING, ['LDAP', 'tcp', { port: 389 }], ['DNS', 'dns', { name: 'example.org', type: 'A' }]] },
  { site: 'HQ', name: 'print-hq-01', role: 'printer', address: '10.20.12.40', services: [PING] },
  { site: 'HQ', name: 'www.example.org', kind: 'website', dns_name: 'www.example.org', services: [['Website', 'http', { url: 'https://www.example.org/' }], ['Certificate', 'tls'], ['Domain', 'domain', { domain: 'example.org' }]] },
  { site: 'Annex', name: 'annex-dist-01', role: 'distribution', address: '10.20.40.2', services: [PING, SSH] },
  { site: 'Annex', name: 'annex-acc-01', role: 'access', address: '10.20.40.11', services: [PING] },
  { site: 'Annex', name: 'annex-fs-01', role: 'server', address: '10.20.41.5', services: [PING, ['File sharing', 'tcp', { port: 445 }]] },
  { site: 'Data center', name: 'ahv-01', address: '10.20.60.11', services: [PING, SSH] },
  { site: 'Data center', name: 'ahv-04', address: '10.20.60.14', services: [PING, SSH] },
  { site: 'Data center', name: 'sql-01', role: 'server', address: '10.20.61.21', labels: ['app:payroll'], services: [PING, ['SQL', 'tcp', { port: 1433 }]] },
  { site: 'Data center', name: 'web-01', role: 'server', address: '10.20.62.10', services: [PING, SSH, ['Website', 'http', { url: 'http://10.20.62.10/' }]] },
  { site: 'Data center', name: 'backup-01', role: 'storage', address: '10.20.63.5', services: [PING, SSH] },
]

/** The setup code from a new server's log. */
export function setupCode(state = STATE): string {
  const log = readFileSync(join(state, 'server.log'), 'utf8')
  const code = /setup_code=([A-Z0-9]{4}-[A-Z0-9]{4})/.exec(log)?.[1]
  if (!code) throw new Error('no setup code in the server log; is the demo database empty?')
  return code
}

/** Runs SQL in the demo database. Checks are off there, so nothing else
 * gives hosts a state. */
export function sql(text: string, state = STATE): void {
  execFileSync(join(state, 'psql'), { input: text })
}

/** Adds the demo data once; later calls do nothing. */
export async function seed(): Promise<void> {
  if (existsSync(DEMO_FILE)) return
  const c = new Client()
  await c.call('POST', '/setup/account', { code: setupCode(), ...DEMO_USER })
  // The first account needs no second step; setting one up turns it on.
  const { secret } = await c.call<{ secret: string }>('POST', '/auth/authenticator')
  const { recovery_codes } = await c.call<{ recovery_codes: string[] }>('POST', '/auth/authenticator/confirm', { code: totp(secret) })
  await c.call('POST', '/setup/basics', { server_name: 'Sentinel demo', time_zone: 'America/Chicago' })
  await c.call('POST', '/setup/finish')

  const folder = new Map<string, number>()
  for (const { name, ...site } of SITES) {
    folder.set(name, (await c.call<{ id: number }>('POST', '/folders', { parent_id: 1, name, site })).id)
  }
  const tags = await c.call<Array<{ id: number; name: string; choices: Array<{ id: number; name: string }> }>>('GET', '/tags/groups')
  const roles = tags.find((g) => g.name === 'Role')
  // The two without one stay in "Needs a look".
  for (const { site, role, services, labels = [], ...host } of HOSTS) {
    const { id } = await c.call<{ id: number }>('POST', '/hosts', { folder_id: folder.get(site), ...host })
    if (role) await c.call('PUT', `/hosts/${id}/tags/${roles?.id}`, { choice_id: roles?.choices.find((r) => r.name === role)?.id })
    if (labels.length > 0) {
      await c.call('PUT', `/hosts/${id}/labels`, { labels: labels.map((l) => ({ key: l.split(':')[0], value: l.split(':')[1] })) })
    }
    for (const [name, kind, params] of services) {
      await c.call('POST', `/hosts/${id}/services`, { name, kind, params: params ?? {} })
    }
  }
  sql(readFileSync(join(HERE, 'demo-states.sql'), 'utf8'))
  // The annex hangs on one switch.
  const hosts = await c.call<{ items: Array<{ id: number; name: string }> }>('GET', '/status/hosts?limit=100')
  const idOf = (name: string) => hosts.items.find((h) => h.name === name)?.id
  await c.call('PUT', `/hosts/${idOf('annex-dist-01')}/relatives`, { parents: [idOf('core-sw-01')], children: [idOf('annex-acc-01'), idOf('annex-fs-01')] })
  const { items } = await c.call<{ items: Array<{ id: number; service: string }> }>('GET', '/problems?q=certificate')
  await c.call('POST', '/problems/actions', { ids: items.map((p) => p.id), action: 'acknowledge', note: 'New certificate ordered.' })

  const past = await c.call<{ items: Array<{ id: number }> }>('GET', '/problems?q=ssh&state=closed&sort=closed&dir=desc')
  await c.call('POST', '/problems/actions', { ids: past.items.slice(0, 1).map((p) => p.id), action: 'comment', note: 'Replaced the fan tray, the switch kept restarting.', fixed: true })

  // Work that goes on, and work to come.
  const after = (hours: number) => new Date(Date.now() + hours * 3_600_000).toISOString()
  await c.call('POST', '/downtimes', { ends_at: after(1.5), reason: 'Printer firmware', targets: [{ kind: 'host', host_id: idOf('print-hq-01') }] })
  await c.call('POST', '/downtimes', { starts_at: after(46), ends_at: after(48), reason: 'UPS battery swap', targets: [{ kind: 'host', host_id: idOf('ups-hq-b') }] })
  await c.call('POST', '/downtimes', { starts_at: after(120), ends_at: after(124), reason: 'Switch updates', targets: [{ kind: 'folder', folder_id: folder.get('Annex') }, { kind: 'tag', group_id: roles?.id, choice_id: roles?.choices[0]?.id }] })

  // Not yet, so that no test meets one that goes on now.
  const first_day = after(48).slice(0, 10)
  await c.call('POST', '/downtimes/series', { reason: 'Nightly backups', repeats: 'daily', from: '01:00', to: '04:00', first_day, targets: [{ kind: 'host', host_id: idOf('backup-01') }] })
  await c.call('POST', '/downtimes/series', { reason: 'Patch Tuesday', repeats: 'monthly', days: ['tue'], week: 2, from: '22:00', to: '02:00', first_day, targets: [{ kind: 'tag', group_id: roles?.id, choice_id: roles?.choices.find((r) => r.name === 'server')?.id }] })

  const demo: Demo = { username: DEMO_USER.username, password: DEMO_USER.password, totpSecret: secret, recoveryCodes: recovery_codes }
  writeFileSync(ADMIN_STATE, JSON.stringify(c.storageState()))
  writeFileSync(DEMO_FILE, JSON.stringify(demo, null, 2))
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  await seed()
  console.log(`Demo data added. Sign in as ${DEMO_USER.username}; password, authenticator secret and recovery codes: ${DEMO_FILE}`)
}
