import { ApiError } from '../api/client'
import { applies, draftToParams, kindDef, type Kind, type ParamDraft } from '../service/kinds'

/** A check on the Add host page: offered, and maybe chosen. */
export interface Pick {
  id: string
  kind: Kind
  name: string
  /** The name it came with. */
  given: string
  /** What the row says, until the check gets another name. */
  label: string
  about: string
  on: boolean
  /** Its settings are unfolded. */
  open: boolean
  params: ParamDraft
  secrets: Record<string, string>
  /** Only makes sense for a host with a DNS name. */
  named?: boolean
  /** Added by the person: removed rather than unchecked. */
  extra?: boolean
}

export const offer = (id: string, kind: Kind, name: string, label: string, about: string, more: Partial<Pick> = {}): Pick => ({
  id,
  kind,
  name,
  given: name,
  label,
  about,
  on: false,
  open: false,
  params: {},
  secrets: {},
  ...more,
})

/** What most devices can be asked. Ping is recommended for all of them. */
export const OFFERED: Pick[] = [
  offer('ping', 'icmp', 'Ping', 'Ping speed and loss', 'warns when it is slow or loses packets', { on: true }),
  offer('web', 'http', 'Web page', 'Web page', 'its own web page loads', { params: { url: '/' } }),
  offer('cert', 'tls', 'Certificate', 'Certificate', 'valid, and for how long'),
  offer('ssh', 'tcp', 'SSH', 'SSH', 'port 22 answers', { params: { port: '22' } }),
  offer('rdp', 'tcp', 'Remote Desktop', 'Remote Desktop', 'port 3389 answers', { params: { port: '3389' } }),
  offer('dns', 'dns', 'DNS name', 'DNS name', 'its name still resolves', { named: true }),
  offer('domain', 'domain', 'Domain expiry', 'Domain expiry', 'how long the domain is still registered', { named: true }),
]

/** The list with one more check of a kind, unfolded. One that is offered under
 * the same name and not chosen yet is that check. `others` are names in use
 * outside the list. */
export function withCheck(kind: Kind, picks: Pick[], others: string[] = []): Pick[] {
  const def = kindDef(kind)
  const base = def?.name ?? kind
  const same = picks.find((p) => !p.on && p.kind === kind && p.given === base)
  // Asked for by hand, it shows even before there is a DNS name.
  if (same) return picks.map((p) => (p === same ? { ...p, on: true, open: true, named: false } : p))
  const taken = new Set([...others, ...picks.filter((p) => p.on).map((p) => p.name)].map((n) => n.trim().toLowerCase()))
  let name = base
  for (let n = 2; taken.has(name.toLowerCase()); n++) name = `${base} ${n}`
  let id = 1
  while (picks.some((p) => p.id === `extra-${id}`)) id++
  return [...picks, offer(`extra-${id}`, kind, name, name, def?.about ?? '', { on: true, open: true, extra: true })]
}

/** What a check's row is called. */
export const titleOf = (p: Pick) => (p.name.trim() && p.name !== p.given ? p.name : p.label)

/** What to send for a check. */
export function toService(p: Pick) {
  const def = kindDef(p.kind)
  return {
    kind: p.kind,
    name: p.name.trim(),
    params: def ? draftToParams(def, p.params) : {},
    secrets: Object.fromEntries(Object.entries(p.secrets).filter(([key, v]) => v !== '' && def?.secrets?.some((s) => s.key === key && applies(def, p.params, s.when)))),
  }
}

/** What was typed, as an address or as a DNS name. A pasted link counts as
 * the host in it. */
export function parseTarget(text: string): { address: string | null; dns_name: string | null } {
  let t = text.trim()
  if (/^https?:\/\//i.test(t)) {
    try {
      t = new URL(t).hostname.replace(/^\[|\]$/g, '')
    } catch {
      // Not a link after all: the server says what is wrong with it.
    }
  }
  if (!t) return { address: null, dns_name: null }
  return /^[\d.]+$/.test(t) || t.includes(':') ? { address: t, dns_name: null } : { address: null, dns_name: t }
}

/** "core-sw-01" from "core-sw-01.example.org"; nothing from an address. A
 * website's name is all of it: "www" says little. */
export function nameFrom(text: string): string {
  const name = parseTarget(text).dns_name ?? ''
  const [first = ''] = name.split('.')
  return first.toLowerCase() === 'www' || name.split('.').length < 3 ? name : first
}

/** The part of a refusal about the nth check, as if it was sent alone. */
export function errorOf(error: unknown, n: number): ApiError | null {
  if (!(error instanceof ApiError)) return null
  const start = `services.${n}.`
  const fields = Object.entries(error.fields).flatMap(([k, v]) => (k.startsWith(start) ? [[k.slice(start.length), v] as const] : []))
  return fields.length ? new ApiError(error.status, error.code, error.message, Object.fromEntries(fields)) : null
}
