import { hostKind, isDevice, type HostKind } from '../host/host-kinds'
import { OFFERED, offer, parseTarget, nameFrom, type Pick } from './picks'

/** One answer to "What do you want to monitor?", and the form it leads to. */
export interface What {
  /** Saved as what the host is. */
  id: HostKind
  title: string
  /** Heads its form: "Add a website". */
  add: string
  about: string
  /** The one thing to type. Without it, nothing is contacted: a job reports in. */
  target?: { label: string; example: string; hint?: string }
  nameExample: string
  /** The check this is all about. A device has none: it has a check of its own
   * and a list to pick from. */
  main?: Pick
  /** The setting of the main check that takes what was typed. */
  into?: string
  /** When to choose from those below. */
  also?: string
  /** Other checks that go well with it. */
  picks: Pick[]
}

const pick = (id: string, more: Partial<Pick> = {}): Pick[] => OFFERED.filter((p) => p.id === id).map((p) => ({ ...p, on: false, ...more }))

/** What goes well with reading a device over SNMP. */
const ON_DEVICES = [...pick('ping', { on: true }), ...pick('web'), ...pick('cert'), ...pick('ssh')]

/** The first answer. It has a page of its own: the server brings its name,
 * address and checks itself. */
export const SERVER = { id: 'server', title: 'Server', about: 'A Linux or Windows server: its CPU, memory, disks and network. A small program on it, the agent, reports them.' }

/** Has a page of its own too: it says what it is and what can be watched. */
export const MEDIA = { id: 'media', title: 'Media server', about: 'Silo: whether it runs well, streams, bandwidth, libraries and space. Read with a key, nothing is installed.' }

/** The same: it brings its nodes and machines. */
export const HYPERVISOR = { id: 'hypervisor', title: 'Hypervisor', about: 'Proxmox: its nodes, virtual machines, containers, storage and backups. Read with a read-only account, nothing is installed.' }

/** In the order they are shown. */
const FORMS: Array<Omit<What, 'title'>> = [
  {
    id: 'network',
    add: 'Add a network device',
    about: 'A switch, router, firewall or access point: its health, and the traffic of every port. Read over SNMP.',
    target: { label: 'Address or DNS name', example: '10.20.0.2' },
    nameExample: 'core-sw-01',
    picks: ON_DEVICES,
  },
  {
    id: 'ups',
    add: 'Add a UPS',
    about: 'A battery backup with a network card. Read over SNMP.',
    target: { label: 'Address or DNS name', example: '10.20.0.30' },
    nameExample: 'ups-hq-01',
    picks: ON_DEVICES,
  },
  {
    id: 'printer',
    add: 'Add a printer',
    about: 'A printer or copier on the network. Read over SNMP.',
    target: { label: 'Address or DNS name', example: '10.20.0.40' },
    nameExample: 'printer-front-desk',
    picks: ON_DEVICES,
  },
  {
    id: 'device',
    add: 'Add a device',
    about: 'A NAS, camera, phone, a server without the agent, or anything else with an address. Pick one or more checks, over SNMP too if it can.',
    target: { label: 'Address or DNS name', example: '10.20.0.2' },
    nameExample: 'core-sw-01',
    picks: OFFERED,
  },
  {
    id: 'website',
    add: 'Add a website',
    about: 'A page loads, fast enough and with the right content.',
    target: { label: 'Web address', example: 'www.example.org', hint: 'Uses https:// unless you type http://.' },
    nameExample: 'www.example.org',
    main: offer('main', 'http', 'Web page', 'Web page', ''),
    into: 'url',
    picks: [...pick('cert', { on: true }), ...pick('domain'), ...pick('dns')],
  },
  {
    id: 'domain',
    add: 'Add a domain name',
    about: 'Warns you before its registration runs out.',
    target: { label: 'Domain', example: 'example.org', hint: 'Without www or anything else in front.' },
    nameExample: 'example.org',
    main: offer('main', 'domain', 'Domain expiry', 'Domain expiry', ''),
    into: 'domain',
    also: 'only if the domain itself leads to a website',
    picks: [...pick('web'), ...pick('cert'), ...pick('dns')],
  },
  {
    id: 'certificate',
    add: 'Add a certificate',
    about: 'Warns you before a TLS (SSL) certificate ends or stops being valid.',
    target: { label: 'Address or DNS name', example: 'mail.example.org' },
    nameExample: 'mail.example.org',
    main: offer('main', 'tls', 'Certificate', 'Certificate', ''),
    picks: [...pick('web'), ...pick('domain')],
  },
  {
    id: 'port',
    add: 'Add a port',
    about: 'A program, such as a mail server or a database, answers on its TCP port.',
    target: { label: 'Address or DNS name', example: '10.20.0.20' },
    nameExample: 'mail-01',
    main: offer('main', 'tcp', 'Port', 'Port', ''),
    picks: [...pick('ping'), ...pick('cert')],
  },
  {
    id: 'dns',
    add: 'Add a DNS record',
    about: 'A name still leads to the right address or value.',
    target: { label: 'Name to look up', example: 'www.example.org' },
    nameExample: 'www.example.org',
    main: offer('main', 'dns', 'DNS name', 'DNS name', ''),
    into: 'name',
    picks: pick('domain'),
  },
  {
    id: 'job',
    add: 'Add a scheduled job',
    about: 'The job calls Sentinel when it is done. If it stays quiet, you see it.',
    nameExample: 'Nightly backup',
    main: offer('main', 'push', 'Job ran', 'Job ran', ''),
    picks: [],
  },
]

export const WHATS: What[] = FORMS.map((f) => ({ ...f, title: hostKind(f.id).title }))

/** A web address as typed, complete. */
export function webUrl(text: string): string {
  const t = text.trim()
  return !t || /^[a-z][a-z\d+.-]*:\/\//i.test(t) ? t : `https://${t}`
}

const parsed = (url: string): URL | null => {
  try {
    return new URL(url)
  } catch {
    return null
  }
}

/** Where the host is, from what was typed. */
export function targetOf(what: What, text: string): { address: string | null; dns_name: string | null } {
  if (what.id !== 'website') return parseTarget(text)
  // What is no web address is for the server to refuse, at the address.
  const url = webUrl(text)
  return parsed(url) ? parseTarget(url) : { address: null, dns_name: null }
}

/** A device goes by the first part of its name, anything else by all of it. */
export function proposedName(what: What, text: string): string {
  if (isDevice(what.id) || what.id === 'port') return nameFrom(text)
  const name = targetOf(what, text).dns_name ?? ''
  return what.id === 'domain' ? bare(name) : name
}

const bare = (name: string) => name.replace(/^www\.(?=.+\.)/i, '')

/** The main check with what was typed filled in, as it will be saved. */
export function mainOf(what: What, main: Pick, text: string): Pick {
  const { address, dns_name } = targetOf(what, text)
  const port = main.params.port?.trim()
  if (what.id === 'port') return port ? { ...main, name: `Port ${port}` } : main
  if (!what.into) return main
  const typed = what.id === 'website' ? webUrl(text) : what.id === 'domain' ? bare(dns_name ?? text.trim()) : (dns_name ?? address ?? '')
  return { ...main, params: { ...main.params, [what.into]: typed } }
}

/** The other checks that make sense for what was typed. */
export function fitting(what: What, picks: Pick[], text: string): Pick[] {
  const named = targetOf(what, text).dns_name !== null
  const url = what.id === 'website' ? parsed(webUrl(text)) : null
  return picks
    .filter((p) => (named || !p.named) && !(p.id === 'cert' && url?.protocol === 'http:'))
    // A website on another port has its certificate there too.
    .map((p) => (p.id === 'cert' && url?.port ? { ...p, params: { port: url.port, ...p.params } } : p))
}
