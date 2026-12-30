import { cx } from '../ui'
import { Heat } from './HeatDraft'

// DRAFT for the owner to look at, not for release: every number in here is
// made up, for 500 hosts and 3,212 services.

type Tone = 'crit' | 'warn' | 'unkn' | 'brand'
interface Row {
  name: string
  n: number
  bad?: Array<[Tone, number, string]>
}

const FILL: Record<Tone, string> = { crit: 'bg-crit', warn: 'bg-warn', unkn: 'bg-unkn', brand: 'bg-brand' }
const INK: Record<Tone, string> = { crit: 'text-crit', warn: 'text-warn', unkn: 'text-unkn', brand: 'text-brand' }
const ICON: Record<Tone, string> = { crit: '✕', warn: '▲', unkn: '?', brand: '◷' }
const RGB: Record<Tone, string> = { crit: 'rgb(var(--crit))', warn: 'rgb(var(--warn))', unkn: 'rgb(var(--unkn))', brand: 'none' }

const SITES: Record<string, Row[]> = {
  Hosts: [
    { name: 'Annex', n: 52, bad: [['crit', 1, 'down'], ['unkn', 2, 'unreachable']] },
    { name: 'HQ', n: 96, bad: [['brand', 1, 'in downtime']] },
    { name: 'Data center', n: 148 },
    { name: 'Clinic', n: 44 },
    { name: 'Library', n: 38 },
    { name: 'Warehouse', n: 36 },
    { name: 'Depot', n: 28 },
    { name: 'North yard', n: 24 },
    { name: 'Fire station', n: 18 },
    { name: 'Airport', n: 16 },
  ],
  Services: [
    { name: 'Annex', n: 290, bad: [['crit', 2, 'critical'], ['unkn', 3, 'unknown']] },
    { name: 'HQ', n: 690, bad: [['crit', 1, 'critical'], ['warn', 1, 'warning'], ['brand', 7, 'in downtime']] },
    { name: 'Data center', n: 1240, bad: [['crit', 1, 'critical'], ['warn', 1, 'warning']] },
    { name: 'Clinic', n: 240 },
    { name: 'Library', n: 190 },
    { name: 'Warehouse', n: 170 },
    { name: 'Depot', n: 130 },
    { name: 'North yard', n: 110 },
    { name: 'Fire station', n: 82 },
    { name: 'Airport', n: 70 },
  ],
}

const KINDS: Record<string, Row[]> = {
  Hosts: [
    { name: 'Servers', n: 164, bad: [['unkn', 1, 'unreachable']] },
    { name: 'Access points', n: 118 },
    { name: 'Switches', n: 92, bad: [['crit', 1, 'down'], ['unkn', 1, 'unreachable']] },
    { name: 'Printers', n: 58, bad: [['brand', 1, 'in downtime']] },
    { name: 'UPSes', n: 34 },
    { name: 'Cameras', n: 22 },
    { name: 'Firewalls', n: 8 },
    { name: 'Websites', n: 4 },
  ],
  Services: [
    { name: 'Ports and traffic', n: 940, bad: [['crit', 2, 'critical']] },
    { name: 'CPU and memory', n: 612, bad: [['unkn', 1, 'unknown']] },
    { name: 'Ping', n: 500, bad: [['crit', 1, 'critical'], ['warn', 1, 'warning'], ['unkn', 2, 'unknown']] },
    { name: 'Storage', n: 388 },
    { name: 'Applications', n: 316, bad: [['crit', 1, 'critical']] },
    { name: 'Power and heat', n: 214 },
    { name: 'Certificates', n: 138, bad: [['warn', 1, 'warning']] },
    { name: 'Printer supplies', n: 104, bad: [['brand', 7, 'in downtime']] },
  ],
}

function rand(seed: number) {
  let a = seed
  return () => {
    a = (a * 1664525 + 1013904223) % 4294967296
    return a / 4294967296
  }
}

export function Box({ name, kind, className = 'mt-4 min-h-[216px]' }: { name: string; kind: string; className?: string }) {
  return (
    <div className={className}>
      {kind === 'sites' && <Sites rows={SITES[name] ?? []} hosts={name === 'Hosts'} />}
      {kind === 'kinds' && <Kinds rows={KINDS[name] ?? []} good={name === 'Hosts' ? 'up' : 'OK'} />}
      {kind === 'day' && <Day name={name} />}
      {kind === 'limits' && <Limits name={name} />}
      {kind === 'ring' && <Ring name={name} />}
      {kind === 'number' && <Big name={name} />}
      {kind === 'bar' && <Bar name={name} />}
      {kind === 'names' && <Names name={name} />}
      {kind === 'table' && <States rows={SITES[name] ?? []} hosts={name === 'Hosts'} />}
      {kind === 'sitetiles' && <SiteTiles rows={SITES[name] ?? []} hosts={name === 'Hosts'} />}
      {kind === 'week' && <Heat name={name} kind="week" parts={[]} />}
      {kind === 'blocks' && <Blocks name={name} rows={SITES[name] ?? []} />}
    </div>
  )
}

const iconOf = (t: Tone, hosts: boolean) => (hosts && t === 'crit' ? '▼' : ICON[t])

function Sites({ rows, hosts }: { rows: Row[]; hosts: boolean }) {
  const most = Math.max(...rows.map((r) => r.n))
  return (
    <ul className="grid gap-[5px] text-[13px] leading-[17px]">
      {rows.map((r) => (
        <li key={r.name} className="grid grid-cols-[6rem_minmax(0,1fr)_auto] items-center gap-3">
          <span className={cx('truncate', r.bad ? 'font-medium' : 'text-muted')}>{r.name}</span>
          <span className="flex h-2 gap-0.5" style={{ width: `${Math.max(6, (100 * r.n) / most)}%` }}>
            {r.bad?.map(([t, n]) => <span key={t} className={cx('shrink-0 rounded-sm', FILL[t])} style={{ width: Math.min(24, 5 + n * 2) }} />)}
            <span className="min-w-1 flex-1 rounded-sm bg-brand/40" />
          </span>
          <span className="flex justify-end gap-2.5 whitespace-nowrap tabular-nums">
            {r.bad?.map(([t, n, w]) => (
              <span key={t} title={`${n} ${w}`}>
                <span className={INK[t]}>{iconOf(t, hosts)}</span> {n}
              </span>
            ))}
            <span className="w-10 text-right text-muted">{r.n.toLocaleString('en-US')}</span>
          </span>
        </li>
      ))}
    </ul>
  )
}

function Kinds({ rows, good }: { rows: Row[]; good: string }) {
  return (
    <ul className="grid h-full grid-cols-2 gap-2 sm:grid-cols-4">
      {rows.map((r) => {
        const worst = r.bad?.[0]
        const edge = worst && { crit: 'bg-crit/15', warn: 'bg-warn/15', unkn: 'bg-unkn/15', brand: 'bg-raised' }[worst[0]]
        return (
          <li key={r.name} className={cx('flex min-h-[92px] flex-col rounded-md px-2.5 py-2.5', edge ?? 'bg-raised/60')}>
            <span className="text-xl font-semibold leading-6 tabular-nums">{r.n.toLocaleString('en-US')}</span>
            <span className="truncate text-[13px] leading-5">{r.name}</span>
            <span className={cx('mt-auto whitespace-nowrap text-xs leading-5', worst ? INK[worst[0]] : 'text-muted')}>{worst && r.bad ? `${iconOf(worst[0], good === 'up')} ${r.bad.length > 1 ? `${r.bad.reduce((a, b) => a + b[1], 0)} not ${good}` : `${worst[1]} ${worst[2]}`}` : `All ${good}`}</span>
          </li>
        )
      })}
    </ul>
  )
}

function Day({ name }: { name: string }) {
  const hosts = name === 'Hosts'
  const next = rand(hosts ? 3 : 8)
  const top = hosts ? 6 : 20
  const bars = Array.from({ length: 48 }, (_, i) => {
    if (i >= 46) return hosts ? { crit: 1, warn: 0, unkn: 2 } : { crit: 4, warn: 2, unkn: 3 }
    if (hosts) return i === 13 || i === 14 ? { crit: 1, warn: 0, unkn: 4 } : i === 30 ? { crit: 1, warn: 0, unkn: 0 } : { crit: 0, warn: 0, unkn: 0 }
    const big = i === 13 || i === 14
    return { crit: big ? 6 : i > 40 ? 1 : 0, warn: big ? 2 : 1 + Math.floor(next() * 2.4), unkn: big ? 9 : 0 }
  })
  return (
    <>
      <p className="mb-2 text-[13px] text-muted">{hosts ? 'Not up' : 'Not OK'}, last 24 hours</p>
      <div className="relative ml-7 h-36">
        {[0, 1, 2].map((q) => (
          <div key={q} className="absolute inset-x-0 border-t border-line/60" style={{ bottom: `${q * 50}%` }}>
            <span className="absolute -left-7 -top-2 w-5 text-right text-xs tabular-nums text-muted">{(top / 2) * q}</span>
          </div>
        ))}
        <div className="absolute inset-0 flex items-end gap-0.5">
          {bars.map((b, i) => (
            <span key={i} className="flex h-full flex-1 flex-col-reverse gap-px">
              {(['crit', 'unkn', 'warn'] as const).map((t) => b[t] > 0 && <span key={t} className={cx('rounded-[1px]', FILL[t])} style={{ height: `${(100 * b[t]) / top}%` }} />)}
            </span>
          ))}
        </div>
      </div>
      <p className="ml-7 mt-1.5 flex justify-between text-xs text-muted">
        {['9 PM', '3 AM', '9 AM', '3 PM', 'Now'].map((t) => (
          <span key={t}>{t}</span>
        ))}
      </p>
    </>
  )
}

const NEXT: Record<string, Array<[string, string, number, string]>> = {
  Hosts: [
    ['core-sw-02', 'answers in 148 ms', 100, 'limit 100 ms'],
    ['dep-ap-04', 'answers in 81 ms', 81, 'limit 100 ms'],
    ['yard-sw-01', 'answers in 74 ms', 74, 'limit 100 ms'],
    ['air-rtr-01', 'answers in 62 ms', 62, 'limit 100 ms'],
    ['clin-ap-11', 'answers in 55 ms', 55, 'limit 100 ms'],
  ],
  Services: [
    ['www.example.org', 'Certificate, 12 days left', 100, 'limit 14 days'],
    ['backup-01', 'Storage /data, 88% full', 97.8, 'limit 90%'],
    ['fs-02', 'Storage D:, 85% full', 94.4, 'limit 90%'],
    ['fw-hq-01', 'Internet 1, 74% busy', 82, 'limit 90%'],
    ['ahv-04', 'Memory, 71% used', 79, 'limit 90%'],
  ],
}

function Limits({ name }: { name: string }) {
  return (
    <>
      <p className="mb-2.5 text-[13px] text-muted">{name === 'Hosts' ? 'Slowest to answer' : 'Closest to a limit'}</p>
      <ul className="grid grid-cols-[minmax(0,1fr)] gap-2.5 text-[13px] leading-[18px]">
        {(NEXT[name] ?? []).map(([host, what, part, limit]) => (
          <li key={host}>
            <p className="flex gap-2">
              <span className="whitespace-nowrap font-medium">{host}</span>
              <span className="truncate text-muted">{what}</span>
              <span className={cx('ml-auto whitespace-nowrap', part >= 100 ? 'text-warn' : 'text-muted')}>{part >= 100 ? `▲ over, ${limit}` : limit}</span>
            </p>
            <span className="mt-1 block h-1.5 rounded-sm bg-raised">
              <span className={cx('block h-full rounded-sm', part >= 100 ? 'bg-warn' : part > 90 ? 'bg-brand' : 'bg-brand/50')} style={{ width: `${part}%` }} />
            </span>
          </li>
        ))}
      </ul>
    </>
  )
}

function Blocks({ name, rows }: { name: string; rows: Row[] }) {
  const hosts = name === 'Hosts'
  const [size, step, high] = hosts ? [7, 9, 8] : [3, 4, 18]
  const next = rand(hosts ? 11 : 42)
  return (
    <>
      <div className="flex flex-wrap gap-x-2 gap-y-2.5">
        {rows.map((r) => {
          const w = Math.max(r.name.length * 6.4, Math.ceil(r.n / high) * step)
          const bad = (r.bad ?? []).flatMap(([t, n]) => Array.from({ length: n }, () => t))
          return (
            <div key={r.name} style={{ width: w }}>
              <p className={cx('overflow-visible whitespace-nowrap text-xs leading-[18px]', bad.length ? 'font-medium' : 'text-muted')}>{r.name}</p>
              <svg aria-hidden width={w} height={high * step - (step - size)}>
                {Array.from({ length: r.n }, (_, i) => {
                  const t = hosts ? bad[i] : undefined
                  const s = next()
                  const o = s < 0.45 ? 0.2 : s < 0.72 ? 0.32 : s < 0.88 ? 0.48 : s < 0.96 ? 0.68 : 0.95
                  const at = { x: Math.floor(i / high) * step, y: (i % high) * step }
                  return t === 'brand' ? (
                    <rect key={i} x={at.x + 0.6} y={at.y + 0.6} width={size - 1.2} height={size - 1.2} fill="none" stroke="rgb(var(--brand))" strokeWidth="1.2" />
                  ) : (
                    <rect key={i} {...at} width={size} height={size} rx={hosts ? 1.5 : 0} fill={t ? RGB[t] : 'rgb(var(--brand))'} opacity={t ? 1 : o} />
                  )
                })}
                {!hosts && bad.map((t, i) => <rect key={`b${i}`} x={Math.floor(i / 8) * 8 + 0.5} y={(i % 8) * 8 + 0.5} width={7} height={7} fill={t === 'brand' ? 'rgb(var(--surface))' : RGB[t]} stroke={t === 'brand' ? 'rgb(var(--brand))' : 'rgb(var(--surface))'} />)}
              </svg>
            </div>
          )
        })}
      </div>
      <p className="mt-2.5 text-xs text-muted">Brighter means closer to a limit</p>
    </>
  )
}

const SUM: Record<string, { ok: number; all: number; good: string; bad: Array<[Tone, number, string]> }> = {
  Hosts: { ok: 496, all: 500, good: 'up', bad: [['crit', 1, 'down'], ['unkn', 2, 'unreachable'], ['brand', 1, 'in downtime']] },
  Services: { ok: 3196, all: 3212, good: 'OK', bad: [['crit', 4, 'critical'], ['warn', 2, 'warning'], ['unkn', 3, 'unknown'], ['brand', 7, 'in downtime']] },
}
const NONE = { ok: 0, all: 0, good: '', bad: [] }
const num = (n: number) => n.toLocaleString('en-US')

function Counts({ name, stack }: { name: string; stack?: boolean }) {
  const s = SUM[name] ?? NONE
  return (
    <ul className={cx('text-sm', stack ? 'grid gap-1.5' : 'flex flex-wrap gap-x-4 gap-y-1')}>
      {s.bad.map(([t, n, w]) => (
        <li key={t} className="whitespace-nowrap">
          <span className={INK[t]}>{iconOf(t, name === 'Hosts')}</span> {n} <span className="text-muted">{w}</span>
        </li>
      ))}
    </ul>
  )
}

function Ring({ name }: { name: string }) {
  const s = SUM[name] ?? NONE
  const r = 76
  const round = 2 * Math.PI * r
  let at = 0
  // Each kind of trouble gets a piece that can be seen, however few it is.
  const parts = s.bad.map(([t, n]) => ({ t, part: 0.035 + (0.6 * n) / s.all }))
  const rest = 1 - parts.reduce((a, p) => a + p.part, 0)
  return (
    <div className="flex h-full flex-col items-center justify-center gap-3.5">
      <div className="relative">
        <svg aria-hidden width="172" height="172" className="-rotate-90">
          {[...parts, { t: null, part: rest }].map((p, i) => {
            const from = at
            at += p.part
            const color = p.t === null ? 'rgb(var(--ok))' : p.t === 'brand' ? 'rgb(var(--brand))' : RGB[p.t]
            return <circle key={i} cx="86" cy="86" r={r} fill="none" stroke={color} strokeWidth="13" strokeDasharray={`${p.part * round - 3} ${round}`} strokeDashoffset={-from * round} />
          })}
        </svg>
        <p className="absolute inset-0 flex flex-col items-center justify-center text-sm text-muted">
          <span className="text-[34px] font-semibold leading-9 tracking-tight text-fg tabular-nums">{num(s.ok)}</span>
          of {num(s.all)} {s.good}
        </p>
      </div>
      <p className="flex gap-3.5 text-sm">
        {s.bad.map(([t, n, w]) => (
          <span key={t} title={`${n} ${w}`}>
            <span className={INK[t]}>{iconOf(t, name === 'Hosts')}</span> {n}
          </span>
        ))}
      </p>
    </div>
  )
}

function Big({ name }: { name: string }) {
  const s = SUM[name] ?? NONE
  return (
    <div className="flex h-full flex-col justify-center">
      <p className="text-[84px] font-semibold leading-[88px] tracking-tighter tabular-nums">{num(s.ok)}</p>
      <p className="mb-4 text-lg text-muted">
        of {num(s.all)} {s.good}
      </p>
      <Counts name={name} />
    </div>
  )
}

function Bar({ name }: { name: string }) {
  const s = SUM[name] ?? NONE
  return (
    <div className="flex h-full flex-col justify-center gap-3.5">
      <p className="text-muted">
        <span className="text-4xl font-semibold tracking-tight text-fg tabular-nums">{num(s.ok)}</span> of {num(s.all)} {s.good}
      </p>
      <div className="flex h-3 gap-0.5 overflow-hidden rounded">
        <span className="flex-1 bg-ok" />
        {s.bad.map(([t, n]) => (
          <span key={t} className={FILL[t]} style={{ width: 14 + n * 5 }} />
        ))}
      </div>
      <Counts name={name} />
    </div>
  )
}

const BADLY: Record<string, Array<[Tone, string, string, string]>> = {
  Hosts: [
    ['crit', 'annex-dist-01', 'down', '42 min'],
    ['unkn', 'annex-acc-01', 'cannot be reached', '41 min'],
    ['unkn', 'annex-fs-01', 'cannot be reached', '41 min'],
    ['brand', 'print-hq-01', 'in downtime until 10 PM', '2 h'],
  ],
  Services: [
    ['crit', 'fw-hq-01', 'VPN to Annex', '42 min'],
    ['crit', 'annex-dist-01', 'Ping, Uplink', '42 min'],
    ['crit', 'sql-01', 'SQL', '3 h 10 min'],
    ['warn', 'core-sw-02', 'Ping, 148 ms', '1 h 5 min'],
    ['warn', 'www.example.org', 'Certificate, 12 days left', '2 d'],
    ['unkn', 'annex-fs-01', 'CPU, Storage', '41 min'],
  ],
}

function Names({ name }: { name: string }) {
  return (
    <ul className="text-sm">
      {(BADLY[name] ?? []).map(([t, host, what, since]) => (
        <li key={host} className="flex items-baseline gap-2.5 border-b border-line/60 py-[7px] last:border-0">
          <span className={cx('w-3 text-center', INK[t])}>{iconOf(t, name === 'Hosts')}</span>
          <span className="font-medium">{host}</span>
          <span className="truncate text-muted">{what}</span>
          <span className="ml-auto whitespace-nowrap text-muted">{since}</span>
        </li>
      ))}
    </ul>
  )
}

function States({ rows, hosts }: { rows: Row[]; hosts: boolean }) {
  const cols: Array<[Tone, string]> = hosts ? [['crit', 'Down'], ['unkn', 'Unreach.'], ['brand', 'Downtime']] : [['crit', 'Critical'], ['warn', 'Warning'], ['unkn', 'Unknown']]
  return (
    <table className="w-full text-[13px] leading-[18px] tabular-nums">
      <thead>
        <tr className="text-right text-muted">
          <th className="pb-1.5 text-left font-normal">Site</th>
          <th className="font-normal">{hosts ? 'Up' : 'OK'}</th>
          {cols.map(([t, w]) => (
            <th key={t} className="pl-3 font-normal">
              {w}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {rows.slice(0, 8).map((r) => (
          <tr key={r.name} className="border-t border-line/60 text-right">
            <td className="py-[3px] text-left">{r.name}</td>
            <td className="text-muted">{num(r.n - (r.bad ?? []).reduce((a, b) => a + b[1], 0))}</td>
            {cols.map(([t]) => {
              const n = r.bad?.find((b) => b[0] === t)?.[1] ?? 0
              return (
                <td key={t} className={n ? cx('font-semibold', INK[t]) : 'text-muted/50'}>
                  {n}
                </td>
              )
            })}
          </tr>
        ))}
      </tbody>
    </table>
  )
}

function SiteTiles({ rows, hosts }: { rows: Row[]; hosts: boolean }) {
  return (
    <ul className="grid grid-cols-5 gap-2">
      {rows.map((r) => {
        const worst = r.bad?.find((b) => b[0] !== 'brand')
        return (
          <li key={r.name} className={cx('flex h-[92px] flex-col rounded-md px-2.5 py-2.5', worst ? 'bg-crit/80 text-bg' : 'bg-ok/20')}>
            <span className="truncate text-[13px] font-medium leading-5">{r.name}</span>
            <span className="mt-auto text-xl font-semibold leading-6 tabular-nums">{worst ? (r.bad ?? []).filter((b) => b[0] !== 'brand').reduce((a, b) => a + b[1], 0) : num(r.n)}</span>
            <span className={cx('text-xs', !worst && 'text-muted')}>{worst ? `not ${hosts ? 'up' : 'OK'}` : hosts ? 'all up' : 'all OK'}</span>
          </li>
        )
      })}
    </ul>
  )
}
