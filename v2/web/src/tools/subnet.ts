// The subnet calculator. It works here and asks nobody.

export interface Subnet {
  version: 4 | 6
  network: string
  bits: number
  /** IPv4 only. */
  mask: string | null
  wildcard: string | null
  broadcast: string | null
  first: string
  last: string
  /** Addresses that devices can have. */
  usable: bigint
  kind: string
}

const WIDTH = { 4: 32, 6: 128 } as const

function read4(text: string): bigint | null {
  const parts = text.split('.')
  if (parts.length !== 4 || !parts.every((p) => /^\d{1,3}$/.test(p) && Number(p) < 256)) return null
  return parts.reduce((n, p) => (n << 8n) | BigInt(p), 0n)
}

function read6(text: string): bigint | null {
  // The last part may be written like IPv4.
  const tail = /^(.*:)(\d+\.\d+\.\d+\.\d+)$/.exec(text)
  if (tail) {
    const v4 = read4(tail[2] ?? '')
    return v4 === null ? null : read6(`${tail[1]}${(v4 >> 16n).toString(16)}:${(v4 & 0xffffn).toString(16)}`)
  }
  const halves = text.split('::')
  if (halves.length > 2) return null
  const groups = (t: string | undefined) => (t ? t.split(':') : [])
  const [front, back] = [groups(halves[0]), groups(halves[1])]
  const missing = 8 - front.length - back.length
  if (halves.length === 2 ? missing < 1 : missing !== 0) return null
  const all = [...front, ...Array<string>(missing).fill('0'), ...back]
  if (!all.every((g) => /^[0-9a-f]{1,4}$/i.test(g))) return null
  return all.reduce((n, g) => (n << 16n) | BigInt(`0x${g}`), 0n)
}

const write4 = (n: bigint) => [24n, 16n, 8n, 0n].map((s) => String((n >> s) & 255n)).join('.')

function write6(n: bigint): string {
  const groups = Array.from({ length: 8 }, (_, i) => ((n >> BigInt(112 - 16 * i)) & 0xffffn).toString(16))
  // The longest run of zeros, the first of those as long, becomes "::".
  let best = { at: 0, length: 0 }
  for (let at = 0; at < 8; at++) {
    let length = 0
    while (groups[at + length] === '0') length++
    if (length > best.length) best = { at, length }
  }
  if (best.length < 2) return groups.join(':')
  return `${groups.slice(0, best.at).join(':')}::${groups.slice(best.at + best.length).join(':')}`
}

const write = (version: 4 | 6, n: bigint) => (version === 4 ? write4(n) : write6(n))

/** The bits of `255.255.255.0`, or of a wildcard such as `0.0.0.255`. */
function bitsOfMask(text: string): number | null {
  const n = read4(text)
  if (n === null) return null
  const mask = n >> 31n === 1n || n === 0n ? n : n ^ 0xffffffffn
  const zeros = 0xffffffffn ^ mask
  if ((zeros & (zeros + 1n)) !== 0n) return null
  return 32 - zeros.toString(2).replace(/^0$/, '').length
}

const RANGES: Array<[string, string]> = [
  ['10.0.0.0/8', 'Private'],
  ['172.16.0.0/12', 'Private'],
  ['192.168.0.0/16', 'Private'],
  ['100.64.0.0/10', 'Shared by internet providers (CGNAT)'],
  ['127.0.0.0/8', 'This computer itself'],
  ['169.254.0.0/16', 'Without DHCP (link-local)'],
  ['224.0.0.0/4', 'Multicast'],
  ['192.0.2.0/24', 'For examples'],
  ['198.51.100.0/24', 'For examples'],
  ['203.0.113.0/24', 'For examples'],
  ['240.0.0.0/4', 'Reserved'],
  ['fc00::/7', 'Private (unique local)'],
  ['fe80::/10', 'Only on the same cable (link-local)'],
  ['ff00::/8', 'Multicast'],
  ['2001:db8::/32', 'For examples'],
  ['::1/128', 'This computer itself'],
]

interface Parsed {
  version: 4 | 6
  address: bigint
  bits: number
}

function parse(text: string): Parsed | null {
  const [head = '', tail, ...more] = text.trim().split(/\s*\/\s*|\s+/)
  if (more.length) return null
  const version = head.includes(':') ? 6 : 4
  const address = version === 6 ? read6(head) : read4(head)
  if (address === null) return null
  if (tail === undefined) return { version, address, bits: WIDTH[version] }
  const bits = /^\d{1,3}$/.test(tail) ? Number(tail) : version === 4 ? bitsOfMask(tail) : null
  return bits === null || bits > WIDTH[version] ? null : { version, address, bits }
}

const size = (version: 4 | 6, bits: number) => 1n << BigInt(WIDTH[version] - bits)

function kindOf(p: Parsed, start: bigint): string {
  for (const [range, name] of RANGES) {
    const r = parse(range)
    if (r && r.version === p.version && p.bits >= r.bits && start >= r.address && start < r.address + size(r.version, r.bits)) return name
  }
  return 'Public'
}

/** `10.20.50.32/24`, `10.20.50.32 255.255.255.0` or `2001:db8::/48`; null
 * when it is none of these. */
export function subnetOf(text: string): Subnet | null {
  const p = parse(text)
  if (!p) return null
  const { version, bits } = p
  const all = size(version, bits)
  const start = p.address - (p.address % all)
  const end = start + all - 1n
  // The first and the last address of an IPv4 network are not for devices,
  // but for links with two ends (/31) and single addresses (/32).
  const inner = version === 4 && bits < 31 ? 1n : 0n
  return {
    version,
    network: write(version, start),
    bits,
    mask: version === 4 ? write4(0x100000000n - all) : null,
    wildcard: version === 4 ? write4(all - 1n) : null,
    broadcast: inner ? write4(end) : null,
    first: write(version, start + inner),
    last: write(version, end - inner),
    usable: all - 2n * inner,
    kind: kindOf(p, start),
  }
}

export const MOST_PARTS = 256

/** The parts of a network when it is split into smaller ones, at most
 * `MOST_PARTS` of them; and how many there are. */
export function split(subnet: Subnet, bits: number): { parts: Subnet[]; total: bigint } {
  const whole = parse(`${subnet.network}/${subnet.bits}`)
  if (!whole || bits < subnet.bits || bits > WIDTH[subnet.version]) return { parts: [], total: 0n }
  const each = size(subnet.version, bits)
  const total = size(subnet.version, subnet.bits) / each
  const shown = Number(total < BigInt(MOST_PARTS) ? total : BigInt(MOST_PARTS))
  const parts = Array.from({ length: shown }, (_, i) => subnetOf(`${write(subnet.version, whole.address + each * BigInt(i))}/${bits}`)).filter((s) => s !== null)
  return { parts, total }
}
