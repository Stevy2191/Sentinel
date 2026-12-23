import type { CheckMode, HostFields, HostLink } from './host'
import type { HostKind } from './host-kinds'

/** A host as typed into the form: everything is text. */
export interface HostDraft {
  name: string
  kind: HostKind
  address: string
  dns_name: string
  addresses: string
  check_mode: CheckMode
  check_port: string
  check_target: 'address' | 'dns_name'
  notes: string
  links: string
}

export const EMPTY_HOST: HostDraft = {
  name: '',
  kind: 'device',
  address: '',
  dns_name: '',
  addresses: '',
  check_mode: 'icmp',
  check_port: '',
  check_target: 'address',
  notes: '',
  links: '',
}

export function toDraft(h: HostFields): HostDraft {
  return {
    name: h.name,
    kind: h.kind,
    address: h.address ?? '',
    dns_name: h.dns_name ?? '',
    addresses: h.addresses.join(', '),
    check_mode: h.check_mode,
    check_port: h.check_port === null ? '' : String(h.check_port),
    check_target: h.check_target ?? 'address',
    notes: h.notes,
    links: h.links.map((l) => `${l.url} ${l.title}`.trim()).join('\n'),
  }
}

/** What to send. The server checks it all and says what is wrong. */
export function fromDraft(d: HostDraft): HostFields {
  const address = d.address.trim() || null
  const dns_name = d.dns_name.trim() || null
  const port = Number(d.check_port)
  return {
    name: d.name.trim(),
    kind: d.kind,
    address,
    dns_name,
    addresses: d.addresses.split(/[\s,]+/).filter(Boolean),
    check_mode: d.check_mode,
    check_port: d.check_mode === 'tcp' && Number.isInteger(port) && port > 0 && port < 65_536 ? port : null,
    // With one of the two there is nothing to choose.
    check_target: address && dns_name ? d.check_target : null,
    notes: d.notes,
    links: d.links
      .split('\n')
      .map((l) => l.trim())
      .filter(Boolean)
      .map((l): HostLink => {
        const [url = '', ...title] = l.split(/\s+/)
        return { url, title: title.join(' ') }
      }),
  }
}
