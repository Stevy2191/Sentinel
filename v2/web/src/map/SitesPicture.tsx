import { useMemo, useState, type KeyboardEvent, type RefObject } from 'react'
import type { Tone } from '../status/states'
import { cx } from '../ui'
import { flowsOf, rateWords, type Rates } from './flow'
import { pathOf } from './bend'
import { cut, cutName, fitting, shrunk, twoLines, width, type LineLook, type Rect } from './map'
import type { SiteLook, SitesMap, looksOf } from './sites'
import { Stream } from './Stream'
import { ownPart, routesOf, siteFlows } from './traffic'
import type { Camera } from './use-zoom'

const STROKE: Record<LineLook['tone'], string> = { ok: 'stroke-ok', warn: 'stroke-warn', crit: 'stroke-crit', unkn: 'stroke-unkn', muted: 'stroke-muted', drawn: 'stroke-brand' }
const FILL: Record<LineLook['tone'], string> = { ok: 'fill-muted', warn: 'fill-warn', crit: 'fill-crit', unkn: 'fill-unkn', muted: 'fill-muted', drawn: 'fill-brand' }
const DASH = { broken: '4 3', guess: '2 4', drawn: '12 4', reached: '10 4 2 4' }

interface SitesPictureProps {
  map: SitesMap
  looks: ReturnType<typeof looksOf>
  camera: Camera
  box: RefObject<HTMLDivElement>
  dragging?: boolean
  /** Dots move on the lines, as much as there is traffic. */
  traffic?: boolean
  /** What the search found; null when nobody searches. */
  found?: Set<number> | null
  /** The one that was looked for. */
  chosen?: number | null
  /** Without these, it is only to look at. */
  onSite?: (site: number) => void
  onLine?: (site: number) => void
}

const press = (run: () => void) => ({
  role: 'button',
  tabIndex: 0,
  onClick: run,
  onKeyDown: (e: KeyboardEvent) => {
    if (e.key !== 'Enter' && e.key !== ' ') return
    e.preventDefault()
    run()
  },
})

/** One box per site, as it was laid out on the server. */
export function SitesPicture({ map, looks, camera, box, dragging, traffic, found = null, chosen = null, onSite, onLine }: SitesPictureProps) {
  const { drawing: d } = map
  // The site that the pointer is on: only what it is linked to keeps its colors.
  const [near, setNear] = useState<number | null>(null)
  const lit = useMemo(() => {
    if (near === null || dragging || found) return null
    const lines = d.lines.flatMap((l, i) => (l.a === near || l.b === near ? [i] : []))
    return { lines: new Set(lines), sites: new Set([near, ...lines.flatMap((i) => [d.lines[i]?.a, d.lines[i]?.b])]) }
  }, [near, dragging, found, d])
  // Words cannot be read from further away; the names stay a bit longer.
  const all = camera.scale >= 0.6
  // From far away, a line stays wide enough to see its color.
  const wide = camera.scale < 0.5 ? 0.5 / camera.scale : 1
  const moving = useMemo(() => (traffic ? siteFlows(map, looks) : null), [traffic, map, looks])
  const flows = useMemo(() => moving && flowsOf(moving.lines), [moving])
  const holes = useMemo(() => (all ? [d.internet_label, ...d.lines.map((l) => l.label)].filter((r) => r !== null) : []), [all, d])
  const routes = useMemo(() => routesOf(d), [d])
  /** A shared line has the color that most lines on it have, so that one that
   * is busy does not color them all: the most common one is drawn last. */
  const order = useMemo(() => {
    const kind = (i: number) => `${looks.lines[i]?.tone} ${looks.lines[i]?.dash}`
    const common = new Map<string, number>()
    d.lines.forEach((_, i) => common.set(kind(i), (common.get(kind(i)) ?? 0) + 1))
    return d.lines.map((_, i) => i).sort((a, b) => (common.get(kind(a)) ?? 0) - (common.get(kind(b)) ?? 0) || (kind(a) < kind(b) ? -1 : 1))
  }, [d, looks])
  const boxes = new Map(d.boxes.map((b) => [b.site, b.rect]))
  /** With moving traffic, a line says how much goes each way. */
  const words = (rates: Rates | null | undefined, a: Rect | null | undefined, b: Rect | null | undefined) => (rates && a && b ? rateWords(rates, a, b) : undefined)
  const name = (id: number) => looks.sites.get(id)?.name ?? ''
  return (
    <div ref={box} className={cx('relative h-full min-h-0 w-full select-none overflow-hidden', onSite && 'touch-none', onSite && (dragging ? 'cursor-grabbing' : 'cursor-grab'))}>
      <svg width="100%" height="100%" role="group" aria-label={`Sites of ${map.name}`} className="block bg-bg text-fg">
        <g transform={`translate(${camera.x} ${camera.y}) scale(${camera.scale})`}>
          <g className={cx('transition-opacity', found ? 'opacity-30' : lit && 'opacity-20')}>
            {order.map((i) => {
              const [look, path] = [looks.lines[i], pathOf(routes[i]?.path ?? d.lines[i]?.path ?? [])]
              return (
                look && (
                  <g key={i}>
                    {look.dash && <path d={path} fill="none" strokeWidth={5 * wide} className="stroke-bg" />}
                    <path d={path} fill="none" strokeWidth={3 * wide} strokeDasharray={look.dash ? DASH[look.dash] : undefined} className={STROKE[look.tone]} />
                  </g>
                )
              )
            })}
          </g>
          {lit &&
            [...lit.lines].map((i) => {
              const look = looks.lines[i]
              return look && <path key={`lit ${i}`} d={pathOf(routes[i]?.path ?? d.lines[i]?.path ?? [])} fill="none" strokeWidth={3 * wide} strokeDasharray={look.dash ? DASH[look.dash] : undefined} className={STROKE[look.tone]} />
            })}
          {d.internet_path.length > 0 && <path d={pathOf(d.internet_path)} fill="none" strokeWidth={3 * wide} className={STROKE[looks.internet?.tone ?? 'muted']} strokeDasharray={looks.internet?.dash ? DASH[looks.internet.dash] : undefined} />}
          {d.lines.map((l, i) => {
            const look = looks.lines[i]
            if (!look) return null
            const words = `${name(l.a)} to ${name(l.b)}${look.words[0] ? `, ${look.words[0]}` : ''}`
            // The one of the two that is further from the main site.
            const far = d.boxes.find((b) => b.site === l.a)?.through === l.b ? l.a : l.b
            return (
              <g key={`${l.a} ${l.b}`} {...(onLine ? press(() => onLine(far)) : {})} aria-label={`Link ${words}`} className={cx('group outline-none', onLine && 'cursor-pointer')}>
                <title>{words}</title>
                <path d={pathOf(routes[i] ? ownPart(routes[i]) : l.path)} fill="none" strokeWidth={14} pointerEvents="stroke" className="stroke-transparent group-hover:stroke-brand/40 group-focus-visible:stroke-brand/40" />
              </g>
            )
          })}
          {all && d.internet_label && looks.internet && <Words at={d.internet_label} look={looks.internet} rates={words(moving?.internet, d.internet, d.main === null ? null : boxes.get(d.main))} />}
          {all && d.lines.map((l, i) => l.label && looks.lines[i] && <Words key={`${l.a} ${l.b}`} at={l.label} look={looks.lines[i]} rates={words(moving?.rates[i], boxes.get(l.a), boxes.get(l.b))} />)}
          {d.not_linked && (
            <text x={d.not_linked.x} y={d.not_linked.y + 13} fontSize={12} fontWeight={600} className="fill-muted">
              NO LINK KNOWN
            </text>
          )}
          {d.internet && <Internet at={d.internet} />}
          {d.boxes.map((b) => {
            const look = looks.sites.get(b.site)
            if (!look) return null
            return (
              <g key={b.site} {...(onSite ? press(() => onSite(b.site)) : {})} onPointerEnter={(e) => onSite && e.pointerType === 'mouse' && setNear(b.site)} onPointerLeave={() => setNear(null)} aria-label={look.full} className={cx('group outline-none transition-opacity', onSite && 'cursor-pointer', (found ? !found.has(b.site) : lit && !lit.sites.has(b.site)) && 'opacity-30')}>
                <title>{look.full}</title>
                <Box at={b.rect} look={look} main={b.site === d.main} small={d.small && b.site !== d.main} link={d.rows && b.site !== d.main} all={all} scale={camera.scale} on={b.site === chosen} />
              </g>
            )
          })}
        </g>
      </svg>
      {flows && <Stream flows={flows} camera={camera} holes={holes} faint={found !== null || lit !== null} />}
    </div>
  )
}

function Internet({ at: r }: { at: Rect }) {
  return (
    <g>
      <rect x={r.x} y={r.y} width={r.w} height={r.h} rx={r.h / 2} className="fill-bg" />
      <rect x={r.x} y={r.y} width={r.w} height={r.h} rx={r.h / 2} strokeWidth={1.2} className="fill-brand/15 stroke-brand" />
      <text x={r.x + r.w / 2} y={r.y + r.h / 2} dy="0.35em" fontSize={13} textAnchor="middle" className="fill-fg">
        Internet
      </text>
    </g>
  )
}

function Words({ at, look, rates }: { at: Rect; look: LineLook; rates: string | undefined }) {
  const size = rates ? shrunk(rates, at.w - 8, 11.5) : 11.5
  const words = rates ?? fitting(look.words, at.w - 8, 11.5)
  if (!words) return null
  return (
    <g pointerEvents="none">
      <rect x={at.x} y={at.y} width={at.w} height={at.h} rx={at.h / 2} className="fill-surface stroke-line" />
      <text x={at.x + at.w / 2} y={at.y + at.h / 2} dy="0.35em" fontSize={size} textAnchor="middle" className={FILL[look.tone]}>
        {words}
      </text>
    </g>
  )
}

const BOX: Record<Tone, string> = { ok: 'stroke-ok', warn: 'stroke-warn', crit: 'stroke-crit', unkn: 'stroke-unkn', muted: 'stroke-line' }

interface BoxProps {
  at: Rect
  look: SiteLook
  main: boolean
  small: boolean
  /** The words of its link are in it. */
  link: boolean
  all: boolean
  scale: number
  on: boolean
}

function Box({ at: r, look, main, small, link, all, scale, on }: BoxProps) {
  const down = look.tone === 'crit'
  const words = link ? (fitting(look.link, r.w - 12, small ? 10.5 : 11.5) ?? '') : ''
  // Without words for its link, a small box says how many devices it has.
  const lines = !all ? [] : small ? [words ? { words, tone: look.linkTone } : { words: look.what, tone: 'muted' as const }] : [{ words: look.what, tone: look.what.endsWith(' down') ? ('warn' as const) : ('muted' as const) }, { words, tone: look.linkTone }].filter((l) => l.words)
  const large = main ? 15 : small ? 12 : 13.5
  const second = small ? 10.5 : 11.5
  // Larger when it is all that can be read.
  const size = all ? large : Math.min(large / scale / 1.4, r.h * 0.5)
  const title = [look.icon, look.name].filter(Boolean).join(' ')
  // A long name takes the line of what is there, before it is shortened.
  const names = all && !small && width(title, size) > r.w - 12 ? twoLines(title, r.w - 12, size) : [title]
  if (names.length > 1 && lines.length > 1) lines.shift()
  const step = small ? 14 : 17
  const top = r.y + r.h / 2 - ((lines.length + names.length - 1) * step) / 2
  const middle = r.x + r.w / 2
  return (
    <>
      <rect x={r.x - 4} y={r.y - 4} width={r.w + 8} height={r.h + 8} rx={11} strokeWidth={2} className={cx('fill-none stroke-brand group-focus-visible:opacity-100', on ? 'opacity-100' : 'opacity-0 group-hover:opacity-50')} />
      <rect x={r.x} y={r.y} width={r.w} height={r.h} rx={8} className="fill-surface" />
      <rect x={r.x} y={r.y} width={r.w} height={r.h} rx={8} strokeWidth={(down ? 2 : 1.2) / Math.min(1, scale)} className={cx(BOX[look.tone], down ? 'fill-crit/20' : 'fill-transparent')} />
      {names.map((words, i) => (
        <text key={`name ${i}`} x={middle} y={top + i * step} dy="0.35em" fontSize={size} fontWeight={down || main ? 600 : 500} textAnchor="middle" className="fill-fg">
          {cutName(words, r.w - 12, size)}
        </text>
      ))}
      {lines.map((l, i) => (
        <text key={i} x={middle} y={top + (i + names.length) * step} dy="0.35em" fontSize={second} textAnchor="middle" className={FILL[l.tone]}>
          {cut(l.words, r.w - 12, second)}
        </text>
      ))}
    </>
  )
}
