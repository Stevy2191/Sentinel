import { useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { Link, useNavigate } from 'react-router'
import { formatValue } from '../../status/graph'
import { yTicks } from '../../status/scale'
import { HOST_STATES, SERVICE_STATES } from '../../status/states'
import { formatTime } from '../../time/format'
import { Lasted } from '../../time/Lasted'
import { useTimeZone } from '../../time/useTimeZone'
import { cx, useNarrow } from '../../ui'
import { BAR, TEXT, type Part } from '../parts'
import { kindName, split, sum, weekDays, type BoxParts, type Closest, type Group, type MapSite, type NamedItem, type Split, type Troubles } from './data'

// The twelve ways to show hosts, and services.

const num = (n: number) => n.toLocaleString('en-US')
const good = (topic: string) => (topic === 'hosts' ? 'up' : 'OK')
const RGB = { crit: 'rgb(var(--crit))', warn: 'rgb(var(--warn))', unkn: 'rgb(var(--unkn))', ok: 'rgb(var(--ok))', brand: 'rgb(var(--brand))', muted: 'rgb(var(--muted) / .5)' }

interface WayProps {
  /** `hosts` or `services`. */
  topic: string
  style: string
  data: BoxParts
  /** The site that the page is about, for links. */
  site: string
}

export function Way({ topic, style, data, site }: WayProps) {
  const at = site && `&folder_id=${site}`
  const { counts, names, day, week, limits, map } = data
  if (counts) {
    const all = split(topic, counts.states, at)
    if (style === 'ring') return <Ring s={all} topic={topic} />
    if (style === 'number') return <Big s={all} topic={topic} />
    if (style === 'bar') return <OneBar s={all} topic={topic} />
    if (style === 'kinds') return <Kinds groups={counts.kinds} topic={topic} at={at} />
    if (style === 'sites') return <Sites groups={counts.sites} topic={topic} />
    if (style === 'sitetiles') return <SiteTiles groups={counts.sites} topic={topic} />
    if (style === 'table') return <States groups={counts.sites} topic={topic} />
  }
  if (names && style === 'names') return <Names items={names.items} total={names.total} topic={topic} at={at} />
  if (day && style === 'day') return <Day steps={day} topic={topic} />
  if (week && style === 'week') return <Week steps={week} topic={topic} />
  if (limits && style === 'limits') return <Limits rows={limits} />
  if (map && style === 'blocks') return <HeatMap sites={map} topic={topic} />
  return <div className="h-full min-h-24 animate-pulse rounded bg-raised" />
}

function Quiet({ children }: { children: ReactNode }) {
  return <p className="text-sm text-muted">{children}</p>
}

/** The counts of what is not fine, each with its icon and word. */
function Counts({ parts, short }: { parts: Array<Part & { n: number }>; short?: boolean }) {
  return (
    <ul className={cx('flex flex-wrap gap-y-1 text-sm', short ? 'justify-center gap-x-3.5' : 'gap-x-4')}>
      {parts.map((p) => (
        <li key={p.word}>
          <Link to={p.to} title={`${num(p.n)} ${p.word}`} className="whitespace-nowrap tabular-nums hover:underline">
            <span aria-hidden className={TEXT[p.tone]}>
              {p.icon}
            </span>{' '}
            {num(p.n)} <span className={short ? 'sr-only' : 'text-muted'}>{p.word}</span>
          </Link>
        </li>
      ))}
    </ul>
  )
}

const R = 76
const ROUND = 2 * Math.PI * R

function Ring({ s, topic }: { s: Split; topic: string }) {
  // Trouble gets a piece that can be seen, however little it is.
  const parts = s.rest.map((p) => ({ tone: p.tone, share: 0.03 + (0.7 * p.n) / Math.max(1, s.all) }))
  const taken = parts.reduce((n, p) => n + p.share, 0)
  const scale = taken > 0 && s.good === 0 ? 1 / taken : taken > 0.94 ? 0.94 / taken : 1
  const pieces = [...parts.map((p) => ({ ...p, share: p.share * scale })), ...(s.good > 0 ? [{ tone: 'ok' as const, share: 1 - taken * scale }] : [])]
  const from = pieces.map((_, i) => pieces.slice(0, i).reduce((n, p) => n + p.share, 0))
  return (
    <div className="flex h-full flex-col items-center justify-center gap-3 max-lg:py-2">
      <div className="relative aspect-square min-h-0 w-full max-w-[13rem] shrink lg:w-auto lg:max-w-full lg:flex-1">
        <svg aria-hidden viewBox="0 0 172 172" className="h-full w-full -rotate-90">
          {pieces.length === 0 && <circle cx="86" cy="86" r={R} fill="none" stroke="rgb(var(--raised))" strokeWidth="12" />}
          {pieces.map((p, i) => (
            <circle key={i} cx="86" cy="86" r={R} fill="none" stroke={RGB[p.tone]} strokeWidth="12" strokeDasharray={pieces.length === 1 ? undefined : `${Math.max(1, p.share * ROUND - 3)} ${ROUND}`} strokeDashoffset={-(from[i] ?? 0) * ROUND} />
          ))}
        </svg>
        <p className="absolute inset-0 flex flex-col items-center justify-center text-sm text-muted">
          <span className="text-[32px] font-semibold leading-9 tracking-tight text-fg tabular-nums">{num(s.good)}</span>
          of {num(s.all)} {good(topic)}
        </p>
      </div>
      {s.rest.length > 0 && <Counts parts={s.rest} short />}
    </div>
  )
}

function Big({ s, topic }: { s: Split; topic: string }) {
  return (
    <div className="flex h-full flex-col justify-center">
      <p className="text-6xl font-semibold tracking-tighter tabular-nums">{num(s.good)}</p>
      <p className="mb-3 mt-1 text-muted">
        of {num(s.all)} {good(topic)}
      </p>
      <Counts parts={s.rest} />
    </div>
  )
}

function OneBar({ s, topic }: { s: Split; topic: string }) {
  return (
    <div className="flex h-full flex-col justify-center gap-3.5">
      <p className="text-muted">
        <span className="text-4xl font-semibold tracking-tight text-fg tabular-nums">{num(s.good)}</span> of {num(s.all)} {good(topic)}
      </p>
      <div aria-hidden className="flex h-3 shrink-0 gap-0.5 overflow-hidden rounded">
        {s.all === 0 && <span className="flex-1 bg-raised" />}
        {s.good > 0 && <span className="bg-ok" style={{ flexGrow: s.good, flexBasis: 0 }} />}
        {s.rest.map((p) => (
          <span key={p.word} className={cx('min-w-2.5', BAR[p.tone])} style={{ flexGrow: p.n, flexBasis: 0 }} />
        ))}
      </div>
      <Counts parts={s.rest} />
    </div>
  )
}

/** Of a tile with trouble in it. */
const TINT = { ok: '', crit: 'bg-crit/15', warn: 'bg-warn/15', unkn: 'bg-unkn/15', brand: 'bg-raised', muted: 'bg-raised/60' }

/** What a tile says at its foot, and how it looks. */
function foot(s: Split, topic: string): { text: string; icon: string; tone: Part['tone'] } {
  const [worst] = s.bad
  if (worst) return { tone: worst.tone, icon: worst.icon, text: s.bad.length > 1 ? `${num(sum(s.bad))} not ${good(topic)}` : `${num(worst.n)} ${worst.word}` }
  const [calm] = s.rest
  if (calm && s.good === 0) return { tone: 'muted', icon: calm.icon, text: calm.word }
  if (calm) return { tone: calm.tone, icon: calm.icon, text: `${num(calm.n)} ${calm.word}` }
  return { tone: 'ok', icon: '✓', text: `All ${good(topic)}` }
}

function Tiles({ tiles, topic }: { tiles: Array<{ key: string; name: string; s: Split; to: string | null }>; topic: string }) {
  if (tiles.length === 0) return <Quiet>Nothing here yet.</Quiet>
  return (
    <ul className="grid min-h-full auto-rows-[minmax(5.25rem,1fr)] grid-cols-[repeat(auto-fill,minmax(8.25rem,1fr))] gap-2">
      {tiles.map(({ key, name, s, to }) => {
        const f = foot(s, topic)
        const inside = (
          <>
            <span className="text-xl font-semibold leading-6 tabular-nums">{num(s.all)}</span>
            <span className="truncate text-[13px] leading-5" title={name}>
              {name}
            </span>
            <span className={cx('mt-auto truncate text-xs leading-5', f.tone === 'ok' ? 'text-muted' : TEXT[f.tone])}>
              <span aria-hidden className={TEXT[f.tone]}>
                {f.icon}
              </span>{' '}
              {f.text}
            </span>
          </>
        )
        const look = cx('flex h-full min-w-0 flex-col rounded-md px-3 py-2.5', TINT[f.tone] || 'bg-raised/60')
        return (
          <li key={key} className="min-w-0">
            {to ? (
              <Link to={to} className={cx(look, 'hover:brightness-110')}>
                {inside}
              </Link>
            ) : (
              <div className={look}>{inside}</div>
            )}
          </li>
        )
      })}
    </ul>
  )
}

/** Trouble first, then the most. */
const byNeed = (a: Split, b: Split) => sum(b.bad) - sum(a.bad) || b.all - a.all

const siteName = (g: Group | MapSite) => g.name ?? 'No site'
const siteLink = (g: Group | MapSite, topic: string) => (g.id === null ? null : `/${topic}?folder_id=${g.id}`)

function Kinds({ groups, topic, at }: { groups: Group[]; topic: string; at: string }) {
  const tiles = groups.map((g) => ({ key: g.name ?? '', name: kindName(g.name, topic), s: split(topic, g.states, at), to: topic === 'hosts' && g.name ? `/hosts?kind=${encodeURIComponent(g.name)}${at}` : null }))
  return <Tiles tiles={tiles} topic={topic} />
}

function SiteTiles({ groups, topic }: { groups: Group[]; topic: string }) {
  const tiles = groups.map((g) => ({ key: String(g.id), name: siteName(g), s: split(topic, g.states), to: siteLink(g, topic) }))
  return <Tiles tiles={tiles.sort((a, b) => byNeed(a.s, b.s))} topic={topic} />
}

function SiteName({ of, topic, strong }: { of: Group; topic: string; strong: boolean }) {
  const to = siteLink(of, topic)
  const look = cx('block truncate', strong ? 'font-medium' : 'text-muted')
  return to ? (
    <Link to={to} title={siteName(of)} className={cx(look, 'hover:underline')}>
      {siteName(of)}
    </Link>
  ) : (
    <span className={look}>{siteName(of)}</span>
  )
}

function Sites({ groups, topic }: { groups: Group[]; topic: string }) {
  const rows = groups.map((g) => ({ g, s: split(topic, g.states, g.id === null ? '' : `&folder_id=${g.id}`) })).sort((a, b) => byNeed(a.s, b.s))
  const most = Math.max(1, ...rows.map((r) => r.s.all))
  if (rows.length === 0) return <Quiet>Nothing here yet.</Quiet>
  return (
    <ul className="grid gap-1.5 text-[13px] leading-[18px]">
      {rows.map(({ g, s }) => (
        <li key={g.id} className="grid grid-cols-[minmax(4rem,7rem)_minmax(0,1fr)_auto] items-center gap-3">
          <SiteName of={g} topic={topic} strong={s.bad.length > 0} />
          <span aria-hidden className="flex h-2 gap-0.5" style={{ width: `${Math.max(5, (100 * s.all) / most)}%` }}>
            {s.rest.map((p) => (
              <span key={p.word} className={cx('min-w-1.5 rounded-sm', BAR[p.tone])} style={{ flexGrow: p.n, flexBasis: 0 }} />
            ))}
            {s.good > 0 && <span className="min-w-1 rounded-sm bg-brand/40" style={{ flexGrow: s.good, flexBasis: 0 }} />}
          </span>
          <span className="flex justify-end gap-2.5 whitespace-nowrap tabular-nums">
            {s.bad.map((p) => (
              <Link key={p.word} to={p.to} title={`${num(p.n)} ${p.word}`} className="hover:underline">
                <span aria-hidden className={TEXT[p.tone]}>
                  {p.icon}
                </span>{' '}
                {num(p.n)}
                <span className="sr-only"> {p.word}</span>
              </Link>
            ))}
            <span className="min-w-8 text-right text-muted">{num(s.all)}</span>
          </span>
        </li>
      ))}
    </ul>
  )
}

const COLUMNS = {
  hosts: [
    ['down', 'Down'],
    ['unreachable', 'Unreachable'],
    ['in trouble', 'In trouble'],
    ['in downtime', 'Downtime'],
  ],
  services: [
    ['critical', 'Critical'],
    ['warning', 'Warning'],
    ['unknown', 'Unknown'],
    ['in downtime', 'Downtime'],
  ],
}

function States({ groups, topic }: { groups: Group[]; topic: string }) {
  const rows = groups.map((g) => ({ g, s: split(topic, g.states, g.id === null ? '' : `&folder_id=${g.id}`) })).sort((a, b) => byNeed(a.s, b.s))
  // A column that nothing is in would only take room.
  const all = topic === 'hosts' ? COLUMNS.hosts : COLUMNS.services
  const columns = all.filter(([word], i) => (topic === 'services' && i < 3) || (topic === 'hosts' && i < 2) || rows.some((r) => r.s.rest.some((p) => p.word === word)))
  if (rows.length === 0) return <Quiet>Nothing here yet.</Quiet>
  return (
    <table className="w-full text-[13px] leading-[18px] tabular-nums">
      <thead className="sticky top-0 bg-surface text-muted">
        <tr className="text-right">
          <th className="pb-1.5 text-left font-normal">Site</th>
          <th className="pb-1.5 pl-1.5 font-normal sm:pl-3">{topic === 'hosts' ? 'Up' : 'OK'}</th>
          {columns.map(([word, label]) => (
            <th key={word} className="pb-1.5 pl-1.5 font-normal sm:pl-3">
              {label}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {rows.map(({ g, s }) => (
          <tr key={g.id} className="border-t border-line/60 text-right">
            <td className="max-w-32 py-1 text-left">
              <SiteName of={g} topic={topic} strong={s.bad.length > 0} />
            </td>
            <td className="pl-1.5 text-muted sm:pl-3">{num(s.good)}</td>
            {columns.map(([word]) => {
              const p = s.rest.find((r) => r.word === word)
              return (
                <td key={word} className="pl-1.5 sm:pl-3">
                  {p ? (
                    <Link to={p.to} className={cx('font-semibold hover:underline', TEXT[p.tone])}>
                      {num(p.n)}
                    </Link>
                  ) : (
                    <span className="text-muted/60">0</span>
                  )}
                </td>
              )
            })}
          </tr>
        ))}
      </tbody>
    </table>
  )
}

/** A phone has no box that scrolls, so a long list would hide what is below it. */
const ON_PHONE = 10

const lookOf = (state: string) => ({ ...HOST_STATES, ...SERVICE_STATES })[state as 'down' | 'critical'] ?? { ...SERVICE_STATES.warning, word: 'In trouble' }

function Names({ items, total, topic, at }: { items: NamedItem[]; total: number; topic: string; at: string }) {
  const shown = items.slice(0, useNarrow() ? ON_PHONE : undefined)
  if (total === 0)
    return (
      <p className="text-sm text-muted">
        <span aria-hidden className="text-ok">
          ✓{' '}
        </span>
        Everything is {good(topic)}.
      </p>
    )
  return (
    <ul className="text-sm">
      {shown.map((i) => {
        const look = lookOf(i.state)
        // From the device: always plain text.
        const what = i.service ? (i.output ? `${i.service}: ${i.output}` : i.service) : i.output || look.word
        return (
          <li key={i.service_id ?? i.host.id} className="flex items-baseline gap-2.5 border-b border-line/60 py-1.5 last:border-0">
            <span title={look.word} className={cx('w-3 shrink-0 text-center', TEXT[look.tone])}>
              <span aria-hidden>{look.icon}</span>
              <span className="sr-only">{look.word}</span>
            </span>
            <Link to={i.service_id ? `/services/${i.service_id}` : `/hosts/${i.host.id}`} className="max-w-[45%] shrink-0 truncate font-medium hover:underline">
              {i.host.name}
            </Link>
            <span className="min-w-0 flex-1 truncate text-muted" title={what}>
              {what}
            </span>
            {i.since && (
              <span className="shrink-0 text-muted">
                <Lasted from={i.since} />
              </span>
            )}
          </li>
        )
      })}
      {total > shown.length && (
        <li className="pt-2">
          <Link to={`/${topic}?state=${topic === 'hosts' ? 'down,unreachable' : 'critical,warning,unknown'}${at}`} className="text-brand hover:underline">
            +{num(total - shown.length)} more
          </Link>
        </li>
      )}
    </ul>
  )
}

const LAYERS = {
  hosts: [
    { key: 'critical', word: 'down', fill: 'bg-crit' },
    { key: 'warning', word: 'in trouble', fill: 'bg-warn' },
    { key: 'unknown', word: 'unreachable', fill: 'bg-unkn' },
  ],
  services: [
    { key: 'critical', word: 'critical', fill: 'bg-crit' },
    { key: 'warning', word: 'warning', fill: 'bg-warn' },
    { key: 'unknown', word: 'unknown', fill: 'bg-unkn' },
  ],
} as const

const layersOf = (topic: string) => (topic === 'hosts' ? LAYERS.hosts : LAYERS.services)
const inAll = (s: Troubles) => s.critical + s.warning + s.unknown

function inWords(s: Troubles, topic: string): string {
  const parts = layersOf(topic).filter((l) => s[l.key] > 0)
  return parts.map((l) => `${num(s[l.key])} ${l.word}`).join(', ') || `all ${good(topic)}`
}

function Day({ steps, topic }: { steps: Troubles[]; topic: string }) {
  const zone = useTimeZone()
  const when = (at: string) => formatTime(new Date(at), zone, 'clock')
  const ticks = yTicks(0, Math.max(4, ...steps.map(inAll))).filter(Number.isInteger)
  const top = ticks.at(-1) ?? 1
  const shown = layersOf(topic).filter((l) => steps.some((s) => s[l.key] > 0))
  return (
    <div className="flex h-full flex-col max-lg:h-56">
      <div className="relative ml-8 mt-2 min-h-12 flex-1">
        {ticks.map((t) => (
          <div key={t} aria-hidden className="absolute inset-x-0 border-t border-line/50" style={{ bottom: `${(100 * t) / top}%` }}>
            <span className="absolute -left-8 -top-2 w-6 text-right text-xs tabular-nums text-muted">{num(t)}</span>
          </div>
        ))}
        <ol aria-label={`Not ${good(topic)} in the last 24 hours`} className="absolute inset-0 flex items-end gap-px">
          {steps.map((s) => (
            <li key={s.at} title={`${when(s.at)}: ${inWords(s, topic)}`} className="flex h-full min-w-0 flex-1 flex-col-reverse gap-px hover:bg-raised/60">
              <span className="sr-only">
                {when(s.at)}: {inWords(s, topic)}
              </span>
              {shown.map((l) => s[l.key] > 0 && <span key={l.key} aria-hidden className={cx('rounded-[1px]', l.fill)} style={{ height: `${(100 * s[l.key]) / top}%` }} />)}
            </li>
          ))}
        </ol>
      </div>
      <p aria-hidden className="ml-8 mt-1.5 flex justify-between text-xs text-muted">
        {[0, 12, 24, 36].map((n) => (
          <span key={n}>{steps[n] && when(steps[n].at)}</span>
        ))}
        <span>now</span>
      </p>
      <p aria-hidden className="ml-8 mt-1.5 flex flex-wrap gap-x-4 text-xs text-muted">
        {shown.length === 0 && `All ${good(topic)} the whole time.`}
        {shown.map((l) => (
          <span key={l.key} className="flex items-center gap-1.5">
            <span className={cx('h-2 w-2 rounded-sm', l.fill)} />
            {l.word}
          </span>
        ))}
      </p>
    </div>
  )
}

function Week({ steps, topic }: { steps: Troubles[]; topic: string }) {
  const zone = useTimeZone()
  const days = weekDays(steps, zone)
  const most = Math.max(1, ...steps.map(inAll))
  // Four steps, so that one of 500 can still be seen.
  const shade = (s: Troubles) => (inAll(s) === 0 ? 0 : 0.35 + 0.65 * Math.sqrt(inAll(s) / most))
  const clock = (h: number) => `${h % 12 || 12} ${h < 12 ? 'AM' : 'PM'}`
  return (
    <div className="flex h-full flex-col max-lg:h-56">
      <div className="grid min-h-0 flex-1 grid-cols-[5.5rem_minmax(0,1fr)] gap-x-2 gap-y-0.5 text-xs">
        {days.map((d) => (
          <div key={d.day} className="contents">
            <span className="self-center truncate text-muted">{d.day}</span>
            <span className="grid grid-cols-[repeat(24,minmax(0,1fr))] gap-0.5">
              {d.hours.map((s, h) => (
                <span key={h} title={s ? `${d.day}, ${clock(h)}: ${inWords(s, topic)}` : undefined} className={cx('relative overflow-hidden rounded-sm', s ? 'bg-raised' : 'border border-line/40')}>
                  {s && inAll(s) > 0 && (
                    <>
                      <span aria-hidden className="absolute inset-0 bg-crit" style={{ opacity: shade(s) }} />
                      <span className="sr-only">
                        {d.day}, {clock(h)}: {inWords(s, topic)}
                      </span>
                    </>
                  )}
                </span>
              ))}
            </span>
          </div>
        ))}
      </div>
      <p aria-hidden className="ml-24 mt-1.5 grid grid-cols-4 text-xs text-muted">
        {[0, 6, 12, 18].map((h) => (
          <span key={h}>{clock(h)}</span>
        ))}
      </p>
      <p className="mt-1.5 text-xs text-muted">{steps.some((s) => inAll(s) > 0) ? `Brighter: more were not ${good(topic)} in that hour, ${num(most)} at most.` : `All ${good(topic)} the whole week.`}</p>
    </div>
  )
}

/** "88%", "12 days left". */
function measured(c: Closest, n: number, limit = false): string {
  if (c.metric === 'days_left') return `${num(Math.round(n))} ${Math.round(n) === 1 ? 'day' : 'days'}${limit ? '' : ' left'}`
  return formatValue(n, c.unit)
}

function Limits({ rows }: { rows: Closest[] }) {
  const shown = rows.slice(0, useNarrow() ? ON_PHONE : undefined)
  if (rows.length === 0) return <Quiet>No check has a limit yet.</Quiet>
  return (
    <ul className="grid grid-cols-[minmax(0,1fr)] gap-2.5 text-[13px] leading-[18px]">
      {shown.map((c) => {
        const over = c.percent >= 100
        return (
          <li key={c.service_id}>
            <p className="flex gap-2">
              <Link to={`/services/${c.service_id}`} className="max-w-[40%] shrink-0 truncate font-medium hover:underline">
                {c.host.name}
              </Link>
              <span className="min-w-0 truncate text-muted" title={c.service}>
                {c.service}, {measured(c, c.value)}
              </span>
              <span className={cx('ml-auto shrink-0 whitespace-nowrap', over ? 'text-warn' : 'text-muted')}>
                {over && '▲ over, '}limit {measured(c, c.limit, true)}
              </span>
            </p>
            <span aria-hidden className="mt-1 block h-1.5 rounded-sm bg-raised">
              <span className={cx('block h-full rounded-sm', over ? 'bg-warn' : c.percent > 90 ? 'bg-brand' : 'bg-brand/50')} style={{ width: `${Math.max(1, Math.min(100, c.percent))}%` }} />
            </span>
          </li>
        )
      })}
    </ul>
  )
}

/** Letters of the heat map that are not a step from 0 to 9. */
const CELL = {
  c: { tone: 'crit', hosts: ['▼', 'down'], services: ['✕', 'critical'] },
  w: { tone: 'warn', hosts: ['▲', 'in trouble'], services: ['▲', 'warning'] },
  u: { tone: 'unkn', hosts: ['?', 'unreachable'], services: ['?', 'unknown'] },
  p: { tone: 'brand', hosts: ['◷', 'in downtime'], services: ['◷', 'in downtime'] },
  n: { tone: 'muted', hosts: ['–', 'not checked now'], services: ['–', 'not checked now'] },
} as const
type Letter = keyof typeof CELL
const WORST = 'cwu'

const wordFor = (cell: string, topic: string) => {
  if (cell in CELL) return CELL[cell as Letter][topic === 'hosts' ? 'hosts' : 'services'][1]
  const step = Number(cell)
  return step === 0 ? good(topic) : `${good(topic)}, ${step * 10}% of the way to a limit`
}

interface Square {
  cell: string
  host: { id: number; name: string }
}

/** Every host or service as a square, by site. */
function HeatMap({ sites, topic }: { sites: MapSite[]; topic: string }) {
  const box = useRef<HTMLDivElement>(null)
  const [room, setRoom] = useState({ w: 0, h: 0 })
  const [at, setAt] = useState<{ square: Square; site: string } | null>(null)
  useLayoutEffect(() => {
    const el = box.current
    if (!el) return
    const watch = new ResizeObserver(() => setRoom({ w: el.clientWidth, h: el.clientHeight }))
    watch.observe(el)
    return () => watch.disconnect()
  }, [])
  const all = sites.map((s) => ({
    site: s,
    // Trouble first, so that it stands together.
    squares: s.hosts.flatMap((h) => [...h.cells].map((cell) => ({ cell, host: h }))).sort((a, b) => order(a.cell) - order(b.cell)),
  }))
  const many = all.reduce((n, s) => n + s.squares.length, 0)
  // As big as fits, names included; a page that is full scrolls.
  const step = many === 0 || room.w === 0 ? 0 : Math.max(5, Math.min(18, Math.floor(Math.sqrt((room.w * Math.max(80, room.h - 22 * Math.ceil(sites.length / Math.max(1, room.w / 130)))) / (many * 1.25)))))
  return (
    <div className="flex h-full flex-col">
      <div ref={box} className="min-h-0 flex-1 max-lg:min-h-40 lg:overflow-auto">
        {many === 0 && <Quiet>Nothing here yet.</Quiet>}
        {step > 0 && (
          <div className="flex flex-wrap gap-x-4 gap-y-2.5">
            {all.map(({ site, squares }) => (
              <SiteBlock key={site.id} site={site} squares={squares} step={step} width={room.w} share={squares.length / many} topic={topic} onAt={(square) => setAt(square && { square, site: siteName(site) })} />
            ))}
          </div>
        )}
      </div>
      <p className="mt-2 shrink-0 truncate text-xs text-muted">
        {at ? (
          <>
            <span className="font-medium text-fg">{at.square.host.name}</span>, {at.site}: {wordFor(at.square.cell, topic)}
          </>
        ) : (
          'A brighter square is closer to a limit.'
        )}
      </p>
    </div>
  )
}

const order = (cell: string) => (WORST.includes(cell) ? WORST.indexOf(cell) : cell === 'p' ? 3 : cell === 'n' ? 20 : 13 - Number(cell))

interface SiteBlockProps {
  site: MapSite
  squares: Square[]
  step: number
  width: number
  /** Of all squares, those of this site. */
  share: number
  topic: string
  onAt: (square: Square | null) => void
}

function SiteBlock({ site, squares, step, width, share, topic, onAt }: SiteBlockProps) {
  const go = useNavigate()
  const size = step - (step > 8 ? 2 : 1)
  const wide = Math.max(1, Math.min(squares.length, Math.floor(width / step), Math.max(Math.ceil(96 / step), Math.floor((share * width * 1.6) / step))))
  const high = Math.ceil(squares.length / wide)
  // One path for each look: thousands of elements would be slow.
  const paths = new Map<string, string>()
  squares.forEach(({ cell }, i) => {
    paths.set(cell, `${paths.get(cell) ?? ''}M${(i % wide) * step} ${Math.floor(i / wide) * step}h${size}v${size}h-${size}z`)
  })
  const find = (e: React.MouseEvent<SVGSVGElement>) => {
    const r = e.currentTarget.getBoundingClientRect()
    const x = Math.floor((e.clientX - r.left) / step)
    const y = Math.floor((e.clientY - r.top) / step)
    return x < 0 || x >= wide || y < 0 ? null : (squares[y * wide + x] ?? null)
  }
  const bad = [...WORST].map((c) => ({ ...CELL[c as Letter], n: squares.filter((s) => s.cell === c).length })).filter((b) => b.n > 0)
  const words = bad.map((b) => `${num(b.n)} ${b[topic === 'hosts' ? 'hosts' : 'services'][1]}`).join(', ') || `all ${good(topic)}`
  return (
    <div>
      <p className={cx('flex gap-2 whitespace-nowrap text-xs leading-5', bad.length === 0 && 'text-muted')}>
        {siteName(site)}
        {bad.map((b) => (
          <span key={b.tone} aria-hidden className="tabular-nums">
            <span className={TEXT[b.tone]}>{b[topic === 'hosts' ? 'hosts' : 'services'][0]}</span> {num(b.n)}
          </span>
        ))}
      </p>
      <svg
        role="img"
        aria-label={`${siteName(site)}: ${num(squares.length)} ${topic}, ${words}`}
        width={wide * step}
        height={high * step}
        className="block cursor-pointer"
        onMouseMove={(e) => onAt(find(e))}
        onMouseLeave={() => onAt(null)}
        onClick={(e) => {
          const square = find(e)
          if (square) void go(`/hosts/${square.host.id}`)
        }}
      >
        {[...paths].map(([cell, d]) =>
          cell === 'p' ? (
            <path key={cell} d={d} fill={RGB.brand} fillOpacity="0.12" stroke={RGB.brand} strokeWidth="1" />
          ) : cell in CELL ? (
            <path key={cell} d={d} fill={cell === 'n' ? 'rgb(var(--raised))' : RGB[CELL[cell as Letter].tone]} />
          ) : (
            <path key={cell} d={d} fill={RGB.brand} fillOpacity={0.22 + 0.078 * Number(cell)} />
          ),
        )}
      </svg>
    </div>
  )
}
