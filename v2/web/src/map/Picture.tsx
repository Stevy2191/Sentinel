import { memo, useMemo, useState, type KeyboardEvent, type PointerEvent, type ReactNode, type RefObject } from 'react'
import { cx } from '../ui'
import type { Tone } from '../status/states'
import { flowsOf, rateWords, type FlowLine } from './flow'
import { flowLines } from './traffic'
import { pathOf } from './bend'
import { boxLook, count, cut, cutName, deviceLook, fitting, inOrder, isDown, lineLook, nameOf, shrunk, siteOfBox, twoLines, unsure, waits, width, worstTone, type BoxLook, type Chosen, type LineLook, type MapChange, type MapDevice, type MapView, type NetworkMap, type Node, type Rect } from './map'
import { Stream } from './Stream'
import type { Camera } from './use-zoom'

const STROKE: Record<Tone, string> = { ok: 'stroke-ok', warn: 'stroke-warn', crit: 'stroke-crit', unkn: 'stroke-unkn', muted: 'stroke-muted' }
const LINE: Record<LineLook['tone'], string> = { ...STROKE, drawn: 'stroke-brand' }
const FILL: Record<LineLook['tone'], string> = { drawn: 'fill-brand',  ok: 'fill-ok', warn: 'fill-warn', crit: 'fill-crit', unkn: 'fill-unkn', muted: 'fill-muted' }
const DASH = { broken: '6 5', guess: '2 4', drawn: '12 4', reached: '10 4 2 4' }
const TIER_NAMES = { internet: 'INTERNET', edge: 'EDGE', core: 'CORE', distribution: 'DISTRIBUTION', access: 'ACCESS' }

/** So many pixels high on the screen, and never more than `most` units, which
 * is what there is room for. */
const sized = (pixels: number, scale: number, most: number) => Math.min(most, pixels / scale)

/** What can still be read. Further away, a site is one box with its name. */
type Level = 'all' | 'names' | 'far'
/** A box that is narrower on the screen has no room for a name. */
const NAMED = 40
const levelOf = (scale: number): Level => (scale >= 0.65 ? 'all' : scale >= 0.5 ? 'names' : 'far')

export interface PictureProps {
  map: NetworkMap
  view: MapView
  /** Dots move on the lines, as much as there is traffic. */
  moving?: boolean
  camera: Camera
  /** The box around it. */
  box: RefObject<HTMLDivElement>
  dragging: boolean
  chosen: Chosen
  /** What the search found; null when nobody searches. */
  found: Set<number> | null
  onChoose: (chosen: Chosen) => void
  onSite: (rect: Rect) => void
  /** Another site, which something here is linked to. */
  onNeighbor?: (site: number) => void
  /** While someone changes the map by hand. */
  edit?: EditProps
  /** On top of it, in the units of the drawing. */
  children?: ReactNode
}

export interface EditProps {
  /** Devices that somebody put where they are. */
  moved: Set<number>
  /** The arrow keys on a box: so many half columns and rows. */
  onNudge: (device: number, columns: number, rows: number) => void
}

/** The map as it was laid out on the server, in the colors of right now. */
export function Picture({ map, view, moving = false, camera, box, dragging, chosen, found, onChoose, onSite, onNeighbor, edit, children }: PictureProps) {
  const [near, setNear] = useState<string | null>(null)
  const level = levelOf(camera.scale)
  // The size of words follows the zoom in steps, so that dragging and small
  // moves draw nothing again.
  const step = camera.scale >= 1 ? 1 : Math.floor(camera.scale * 20) / 20
  const lines = useMemo(() => (moving ? flowLines(map, view.color) : null), [moving, map, view.color])
  const flows = useMemo(() => lines && flowsOf(lines), [lines])
  // What stands on lines, or in front of them, stays free of dots.
  const holes = useMemo(() => {
    const d = map.drawing
    if (level === 'far') return !found && d.frames.length > 1 ? d.frames.map((f) => f.rect) : []
    return [...d.notes.map((n) => n.rect), ...(level === 'all' && !found ? d.lines.flatMap((l) => l.label ?? []) : [])]
  }, [map.drawing, level, found])
  return (
    <div ref={box} className={cx('relative h-full min-h-0 w-full touch-none select-none overflow-hidden', dragging ? 'cursor-grabbing' : 'cursor-grab')}>
      <svg width="100%" height="100%" role="group" aria-label={`Map of ${map.name}`} className="block text-fg" onClick={(e) => e.target === e.currentTarget && onChoose(null)}>
        <g transform={`translate(${camera.x} ${camera.y}) scale(${camera.scale})`}>
          <Drawn map={map} view={view} level={level} scale={step} chosen={chosen} found={found} rates={lines} onChoose={onChoose} onSite={onSite} onNeighbor={onNeighbor} edit={edit} near={edit || dragging ? null : near} onNear={setNear} />
          {children}
        </g>
      </svg>
      {flows && <Stream flows={flows} camera={camera} holes={holes} faint={found !== null || (near !== null && !edit && !dragging)} />}
    </div>
  )
}

const ARROWS: Record<string, [number, number]> = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }

const press = (run: () => void, nudge?: (columns: number, rows: number) => void) => ({
  role: 'button',
  tabIndex: 0,
  onClick: run,
  onKeyDown: (e: KeyboardEvent) => {
    const arrow = nudge && ARROWS[e.key]
    if (arrow) {
      e.preventDefault()
      nudge(...arrow)
    }
    if (e.key !== 'Enter' && e.key !== ' ') return
    e.preventDefault()
    run()
  },
})

type DrawnProps = Pick<PictureProps, 'map' | 'view' | 'chosen' | 'found' | 'onChoose' | 'onSite' | 'onNeighbor' | 'edit'> & {
  /** What the pointer is on, a box or a whole site: only what it is linked to
   * keeps its colors. */
  near: string | null
  onNear: (key: string | null) => void
  level: Level
  scale: number
  /** With moving traffic: what each line carries. */
  rates: FlowLine[] | null
}

const Drawn = memo(function Drawn({ map, view, level, scale, chosen, found, rates, onChoose, onSite, onNeighbor, edit, near, onNear }: DrawnProps) {
  const { drawing: d } = map
  const devices = useMemo(() => new Map(map.devices.map((x) => [x.id, x])), [map.devices])
  const looks = useMemo(() => {
    const links = new Map(map.links.map((l) => [l.id, l]))
    return d.lines.map((l) => lineLook(l.links.flatMap((id) => links.get(id) ?? []), view.color, map.now))
  }, [d.lines, map.links, map.now, view.color])
  const thin = useMemo(() => {
    const links = new Map(map.links.map((l) => [l.id, l]))
    return d.lines.map((l) => waits(l, l.links.map((id) => links.get(id))))
  }, [d.lines, map.links])
  const groups = useMemo(() => inOrder(d.lines, looks), [d.lines, looks])
  const isGuess = (i: number) => unsure(looks[i])
  const has = (n: Node) => chosen !== null && 'device' in chosen && n.devices.includes(chosen.device)
  const names = new Map(map.sites.map((s) => [s.id, nameOf(s)]))
  const frames = d.frames.map((f) => {
    const vlans = map.group === 'vlan'
    const own = map.devices.filter((x) => (vlans ? x.vlan : x.site_id) === f.site)
    const name = vlans ? f.site !== null && `VLAN ${f.site}` : f.site !== null && names.get(f.site)
    return { ...f, own, name: name || (vlans ? 'VLAN not known' : 'No site'), down: own.filter(isDown).length }
  })
  // From far away one large box stands for each site. One site alone keeps
  // its boxes, and so does a search: they have their names then.
  const whole = level === 'far' && !found && frames.length > 1
  // As large as its name fits in two lines.
  const sizeIn = (f: { rect: Rect; name: string }) => [15, 14, 13, 12, 11, 10].map((n) => n / scale).find((n) => n * 4.4 <= f.rect.h && !twoLines(f.name, f.rect.w * 0.92, n).some((l) => l.endsWith('…'))) ?? 9 / scale
  const lit = useMemo(() => litBy(map, near), [map, near])
  const pointed = (key: string) => ({ onPointerEnter: (e: PointerEvent) => void (e.pointerType === 'mouse' && onNear(key)), onPointerLeave: () => onNear(null) })
  const label = (i: number) => {
    const l = d.lines[i]
    const [a, b] = l ? [d.nodes[l.from], d.nodes[l.to]] : []
    return [a, b].map((n) => n && boxLook(n, devices, view, map.now, map.neighbors).name).join(' to ')
  }
  /** With moving traffic, a line says how much goes each way. */
  const ratesAt = (i: number) => {
    const [l, both] = [d.lines[i], rates?.[i]?.rates]
    const [a, b] = l ? [d.nodes[l.from], d.nodes[l.to]] : []
    return both && a && b ? rateWords(both, a.rect, b.rect) : undefined
  }
  const changes = useMemo(() => new Map(map.changes.map((c) => [c.id, c])), [map.changes])
  return (
    <g fontFamily="inherit">
      {frames.map((f) => (
        <rect key={`frame ${f.site}`} x={f.rect.x} y={f.rect.y} width={f.rect.w} height={f.rect.h} rx={12} pointerEvents="none" className={cx('fill-bg', f.down > 0 ? 'stroke-crit/60' : 'stroke-line')} />
      ))}
      {level !== 'far' && d.zones.map((z) => <ZoneShape key={`zone ${z.id}`} zone={z} change={changes.get(z.id)} size={sized(11, scale, 14)} on={chosen !== null && 'zone' in chosen && chosen.zone === z.id} onChoose={edit && (() => onChoose({ zone: z.id }))} />)}
      {level !== 'far' && <Captions map={map} size={sized(10, scale, 13)} />}
      {groups.map((g) => (
        <g key={g.join()} className={cx('transition-opacity', found ? 'opacity-40' : lit && 'opacity-20')}>
          {/* What a line crosses gets a gap, but not those of its own trunk. */}
          {g.map((i) => (
            <path key={i} d={pathOf(d.lines[i]?.path ?? [])} fill="none" className="stroke-bg" strokeWidth={7} strokeLinejoin="round" />
          ))}
          {[...g.filter(isGuess), null, ...g.filter((i) => !isGuess(i))].map((i) =>
            i === null ? (
              // Dots would shine through at the edges of a line on top of them.
              g.some(isGuess) && <path key="between" d={g.filter((n) => !isGuess(n)).map((n) => pathOf(d.lines[n]?.path ?? [])).join('')} fill="none" className="stroke-bg" strokeWidth={5} strokeLinejoin="round" />
            ) : (
              <LineShape key={i} path={pathOf(d.lines[i]?.path ?? [])} look={looks[i]} thin={Boolean(thin[i])} scale={scale} />
            ),
          )}
        </g>
      ))}
      {lit &&
        !found &&
        d.lines.map((l, i) => lit.lines.has(i) && <LineShape key={`lit ${i}`} path={pathOf(l.path)} look={looks[i]} thin={Boolean(thin[i])} scale={scale} />)}
      {d.lines.map((l, i) => {
        const id = l.links[0]
        if (id === undefined) return null
        const words = looks[i]?.words[0]
        const on = chosen !== null && 'link' in chosen && l.links.includes(chosen.link)
        return (
          <g key={id} {...press(() => onChoose({ link: id }))} aria-label={`Link ${label(i)}${words ? `, ${words}` : ''}`} aria-pressed={on} className="group cursor-pointer outline-none">
            <title>{`${label(i)}${words ? `\n${words}` : ''}`}</title>
            <path d={pathOf(l.path)} fill="none" stroke="transparent" strokeWidth={14} pointerEvents="stroke" />
            <path d={pathOf(l.path)} fill="none" strokeWidth={rates?.[i]?.rates ? 20 : 9} strokeLinejoin="round" className={cx('stroke-brand/40 group-hover:opacity-100 group-focus-visible:opacity-100', on ? 'opacity-100' : 'opacity-0')} />
          </g>
        )
      })}
      {level === 'all' && !found && d.lines.map((l, i) => l.label && looks[i] && <Words key={l.links[0]} at={l.label} look={looks[i]} rates={ratesAt(i)} size={sized(10, scale, 12)} plain={Boolean(thin[i])} pair={l.pair} />)}
      {level !== 'far' &&
        frames.map((f) => {
          const { site } = f
          const title = (
            <text key={`title ${site}`} x={f.title.x} y={f.title.y + 13} fontSize={sized(11, scale, 14)} fontWeight={600} className={cx(edit && site !== null ? 'fill-brand' : 'fill-muted')}>
              {titleOf(f.name, f.own, f.title.w, sized(11, scale, 14)).map((words, i) => (
                <tspan key={i} x={f.title.x} dy={i * sized(11, scale, 14) * 1.2}>
                  {words}
                </tspan>
              ))}
              <title>{f.name}</title>
            </text>
          )
          if (!edit || site === null) return title
          return (
            <g key={`title ${site}`} {...press(() => onChoose({ site }))} aria-label={`Site ${f.name}`} className="group cursor-pointer outline-none">
              <rect x={f.title.x - 6} y={f.title.y - 2} width={f.title.w + 12} height={f.title.h + 4} rx={4} className="fill-transparent group-hover:fill-brand/10 group-focus-visible:fill-brand/20" />
              {title}
            </g>
          )
        })}
      {d.nodes.map((n, i) => {
        const id = n.devices[0]
        if (id === undefined) return null
        const look = boxLook(n, devices, view, map.now, map.neighbors)
        const faint = found !== null && !n.devices.some((x) => found.has(x))
        const dark = faint || (lit !== null && !found && !lit.boxes.has(i))
        const shape = <Box node={n} look={look} level={level} named={!whole} scale={scale} on={has(n)} />
        const other = siteOfBox(id)
        if (other !== null && onNeighbor && map.neighbors?.some((s) => s.id === other)) {
          return (
            <g key={id} {...press(() => onNeighbor(other))} {...pointed(`box ${i}`)} aria-label={look.full} className={cx('group cursor-pointer outline-none transition-opacity', dark && 'opacity-30')}>
              <title>{`Go to ${look.name}`}</title>
              {shape}
            </g>
          )
        }
        if (id < 0) {
          return (
            <g key={id} className={cx('transition-opacity', dark && 'opacity-30')}>
              <title>{look.full}</title>
              {shape}
            </g>
          )
        }
        return (
          <g
            key={id}
            {...press(() => onChoose({ device: id }), edit && n.devices.length === 1 ? (columns, rows) => edit.onNudge(id, columns, rows) : undefined)}
            {...pointed(`box ${i}`)}
            data-grab={edit && n.devices.length === 1 ? `device ${id}` : undefined}
            aria-label={look.full}
            aria-pressed={has(n)}
            className={cx('group outline-none transition-opacity', edit && n.devices.length === 1 ? 'cursor-move' : 'cursor-pointer', dark && 'opacity-30')}
          >
            <title>{look.full}</title>
            {shape}
            {edit?.moved.has(id) && <PinSign x={n.rect.x + n.rect.w - 4} y={n.rect.y} />}
          </g>
        )
      })}
      {level !== 'far' && d.notes.map((n) => <NoteShape key={`note ${n.id}`} rect={n.rect} change={changes.get(n.id)} size={sized(11, scale, 13)} on={chosen !== null && 'note' in chosen && chosen.note === n.id} grab={edit && `note ${n.id}`} onChoose={edit && (() => onChoose({ note: n.id }))} />)}
      {whole && frames.map((f) => (
        <g key={`site ${f.site}`} {...pointed(`site ${f.site}`)} className={cx('transition-opacity', lit && !lit.sites.has(f.site) && 'opacity-40')}>
          <Site rect={f.rect} name={f.name} own={f.own} size={sizeIn(f)} scale={scale} onOpen={() => onSite(f.rect)} />
        </g>
      ))}
    </g>
  )
})

/** The boxes and lines that one box, or a whole site, is linked to. */
function litBy(map: NetworkMap, near: string | null) {
  if (near === null) return null
  const d = map.drawing
  const [kind, id] = near.split(' ')
  const by = new Map(map.devices.map((x) => [x.id, map.group === 'vlan' ? x.vlan : x.site_id]))
  const siteOf = (n: number) => by.get(d.nodes[n]?.devices[0] ?? 0)
  const own = (n: number) => (kind === 'box' ? n === Number(id) : String(siteOf(n)) === id)
  const lines = new Set(d.lines.flatMap((l, i) => (own(l.from) || own(l.to) ? [i] : [])))
  const boxes = new Set([...d.nodes.keys()].filter(own))
  for (const i of lines) for (const n of [d.lines[i]?.from, d.lines[i]?.to]) if (n !== undefined) boxes.add(n)
  return { lines, boxes, sites: new Set([...boxes].map(siteOf)) }
}

/** With how many devices it has, where there is room. */
function titleOf(site: string, own: MapDevice[], room: number, size: number): string[] {
  const name = site.toUpperCase()
  const one = fitting([`${name} · ${count(own.length, 'device')}`, `${name} · ${own.length}`, name], room, size)
  if (one) return [one]
  const [first = '', second = ''] = twoLines(name, room, size)
  return [first, fitting([`${second} · ${count(own.length, 'device')}`, `${second} · ${own.length}`], room, size) ?? second]
}

function Captions({ map, size }: { map: NetworkMap; size: number }) {
  return map.drawing.captions.map((c) => (
    <text key={`${c.rect.x} ${c.rect.y}`} x={c.rect.x} y={c.rect.y + 12} fontSize={size} fontWeight={600} className="fill-muted/80">
      {c.caption === 'not_linked' ? 'NOT LINKED' : c.caption.tier === 'internet' && map.neighbors?.length ? 'LEADS TO' : TIER_NAMES[c.caption.tier]}
    </text>
  ))
}

function LineShape({ path, look, thin, scale }: { path: string; look: LineLook | undefined; thin: boolean; scale: number }) {
  if (!look) return null
  const dash = thin ? DASH.broken : look.dash ? DASH[look.dash] : undefined
  // From far away, a line stays wide enough to see its color.
  const wide = (thin ? 1.5 : look.dash === 'drawn' || look.dash === 'reached' ? 2 : 3) * (scale < 0.5 ? 0.5 / scale : 1)
  const tone = thin && look.tone === 'ok' ? 'muted' : look.tone
  return (
    <>
      {/* What is under a dashed line does not shine through. */}
      {dash && <path d={path} fill="none" className="stroke-bg" strokeWidth={wide + 2 / Math.min(1, scale)} strokeLinejoin="round" />}
      <path d={path} fill="none" className={LINE[tone]} strokeWidth={wide} strokeLinejoin="round" strokeDasharray={dash} />
    </>
  )
}

function Words({ at, look, rates, size: most, plain, pair }: { at: Rect; look: LineLook; rates: string | undefined; size: number; plain: boolean; pair: boolean }) {
  const size = rates ? shrunk(rates, at.w - 8, most) : most
  // What somebody wrote is shortened before it is left out.
  const words = pair ? 'HA' : (rates ?? fitting(look.words, at.w - 8, size) ?? (look.dash === 'drawn' && look.words[0] ? cut(look.words[0], at.w - 8, size) : undefined))
  if (!words) return null
  return (
    <g pointerEvents="none">
      <rect x={at.x} y={at.y} width={at.w} height={at.h} rx={at.h / 2} className="fill-surface stroke-line" />
      <text x={at.x + at.w / 2} y={at.y + at.h / 2 + size * 0.36} fontSize={size} textAnchor="middle" className={plain && look.tone === 'ok' ? 'fill-muted' : FILL[look.tone]}>
        {words}
      </text>
    </g>
  )
}

function Box({ node, look, level, named, scale, on }: { node: Node; look: BoxLook; level: Level; named: boolean; scale: number; on: boolean }) {
  const r = node.rect
  const cloud = (node.devices[0] ?? 0) < 0
  const folded = node.devices.length > 1
  const down = look.tone === 'crit'
  const middle = r.x + r.w / 2
  const more = level === 'all' ? look.more : ''
  // Status is never color alone; when it is small, only trouble has a sign.
  const icon = level === 'all' || look.tone !== 'ok' ? look.icon || (folded && look.tone !== 'ok' && look.tone !== 'muted' ? '!' : '') : ''
  const name = level === 'far' && !(named && r.w * scale >= NAMED) ? icon : [icon, look.name].filter(Boolean).join(' ')
  // Smaller before it is shortened, as long as it can be read.
  const large = level === 'far' ? sized(12, scale, r.h * 0.6) : sized(12, scale, more ? 14 : 18)
  const size = Math.max(Math.min(large, (r.w - 10) / width(name || ' ', 1)), sized(9, scale, large))
  const second = sized(10, scale, 12)
  const words = cutName(name, r.w - 10, size)
  // The name of another site is read as a whole, in two lines if need be.
  const other = siteOfBox(node.devices[0] ?? 0) !== null
  const halves = Math.min(size, sized(10, scale, r.h * 0.4))
  const two = other && level !== 'far' && width(name, size) > r.w - 10 ? twoLines(name, r.w - 10, halves) : null
  const y = r.y + r.h / 2
  return (
    <>
      <rect x={r.x - 4} y={r.y - 4} width={r.w + 8} height={r.h + 8} rx={cloud && !other ? (r.h + 8) / 2 : 11} strokeWidth={2} className={cx('fill-none stroke-brand group-focus-visible:opacity-100', on ? 'opacity-100' : 'opacity-0 group-hover:opacity-50')} />
      {/* So that lines end at the box, whatever its tint. */}
      <rect x={r.x} y={r.y} width={r.w} height={r.h} rx={cloud && !other ? r.h / 2 : 8} className="fill-surface" />
      <rect
        x={r.x}
        y={r.y}
        width={r.w}
        height={r.h}
        rx={cloud && !other ? r.h / 2 : 8}
        strokeWidth={(down ? 2 : 1.2) / Math.min(1, scale)}
        strokeDasharray={folded ? '4 3' : undefined}
        className={cx(cloud ? 'fill-brand/15 stroke-brand' : STROKE[look.tone], !cloud && (down ? 'fill-crit/20' : 'fill-transparent'))}
      />
      {look.hypervisor && <rect x={r.x + 3} y={r.y + 3} width={r.w - 6} height={r.h - 6} rx={5} strokeWidth={1.2 / Math.min(1, scale)} className={cx('fill-none', STROKE[look.tone])} />}
      {(two ?? [words]).map((line, i) => (
        <text key={i} x={middle} y={two ? y + halves * 0.35 + (i - (two.length - 1) / 2) * halves * 1.15 : more ? y - 3 : y + size * 0.35} fontSize={two ? halves : size} fontWeight={down ? 600 : 500} textAnchor="middle" className="fill-fg">
          {line}
        </text>
      ))}
      {more && (
        <text x={middle} y={y + 14} fontSize={second} textAnchor="middle" className={down ? 'fill-crit' : 'fill-muted'}>
          {cut(more, r.w - 10, second)}
        </text>
      )}
    </>
  )
}

/** A whole site from far away. */
function Site({ rect: r, name, own, size, scale, onOpen }: { rect: Rect; name: string; own: MapDevice[]; size: number; scale: number; onOpen: () => void }) {
  const tone = worstTone(own.map((d) => deviceLook(d).tone))
  const down = own.filter(isDown).length
  const more = down > 0 ? `${down} down` : count(own.length, 'device')
  const y = r.y + r.h / 2
  const names = twoLines(name, r.w * 0.92, size)
  return (
    <g {...press(onOpen)} aria-label={`${name}, ${count(own.length, 'device')}${down > 0 ? `, ${down} down` : ''}`} className="group cursor-pointer outline-none">
      <title>{name}</title>
      <rect x={r.x} y={r.y} width={r.w} height={r.h} rx={12} className="fill-surface" />
      <rect x={r.x} y={r.y} width={r.w} height={r.h} rx={12} strokeWidth={1.5 / scale} className={cx(STROKE[tone], down > 0 ? 'fill-crit/20' : 'fill-transparent', 'group-hover:fill-brand/10 group-focus-visible:stroke-brand')} />
      {names.map((words, i) => (
        <text key={i} x={r.x + r.w / 2} y={y - (names.length - 1 - i) * size * 1.2} fontSize={size} fontWeight={600} textAnchor="middle" className="fill-fg">
          {words}
        </text>
      ))}
      <text x={r.x + r.w / 2} y={y + size * 1.1} fontSize={size * 0.8} textAnchor="middle" className={down > 0 ? 'fill-crit' : 'fill-muted'}>
        {more}
      </text>
    </g>
  )
}

/** It says that somebody put the box there. */
function PinSign({ x, y }: { x: number; y: number }) {
  return (
    <g transform={`translate(${x} ${y})`} pointerEvents="none">
      <circle r={7} className="fill-brand stroke-bg" strokeWidth={1.5} />
      <path d="M-2.2 -3.4H2.2M-1.4 -3.4V-0.4L-2.6 1H2.6L1.4 -0.4V-3.4M0 1V4" fill="none" strokeWidth={1.2} strokeLinecap="round" strokeLinejoin="round" className="stroke-bg" />
    </g>
  )
}

const wrote = (c: MapChange) => `${c.words}\n${c.by}, ${new Date(c.at * 1000).toLocaleDateString('en-US', { month: 'short', day: 'numeric', year: 'numeric' })}`

interface ByHand {
  change: MapChange | undefined
  size: number
  on: boolean
  onChoose: (() => void) | undefined
}

function NoteShape({ rect: r, change, size, on, grab, onChoose }: ByHand & { rect: Rect; grab: string | undefined }) {
  if (!change) return null
  const lines = twoLines(change.words, r.w - 16, size)
  const step = size * 1.25
  const top = r.y + r.h / 2 - ((lines.length - 1) * step) / 2 + size * 0.35
  return (
    <g {...(onChoose ? press(onChoose) : {})} data-grab={grab} aria-label={`Note: ${change.words}`} className={cx('group outline-none', onChoose && 'cursor-move')}>
      <title>{wrote(change)}</title>
      <rect x={r.x} y={r.y} width={r.w} height={r.h} rx={3} className="fill-surface" />
      <rect x={r.x} y={r.y} width={r.w} height={r.h} rx={3} strokeWidth={on ? 2.5 : 1} className={cx('fill-warn/15', on ? 'stroke-brand' : 'stroke-warn/50 group-focus-visible:stroke-brand')} />
      {lines.map((l, i) => (
        <text key={i} x={r.x + 8} y={top + i * step} fontSize={size} className="fill-fg">
          {l}
        </text>
      ))}
    </g>
  )
}

function ZoneShape({ zone: z, change, size, on, onChoose }: ByHand & { zone: { rect: Rect; title: Rect } }) {
  if (!change) return null
  const { rect: r, title: t } = z
  return (
    <>
      <rect x={r.x} y={r.y} width={r.w} height={r.h} rx={8} pointerEvents="none" strokeWidth={on ? 2 : 1} className={cx('fill-info/10', on ? 'stroke-brand' : 'stroke-info/30')} />
      <g {...(onChoose ? press(onChoose) : {})} aria-label={`Zone ${change.words}`} className={cx('group outline-none', onChoose && 'cursor-pointer')}>
        <title>{wrote(change)}</title>
        {onChoose && <rect x={t.x - 4} y={t.y} width={t.w} height={t.h + 2} rx={4} className="fill-transparent group-hover:fill-brand/10 group-focus-visible:fill-brand/20" />}
        <text x={t.x} y={t.y + 12} fontSize={size} fontWeight={600} className="fill-info">
          {cut(change.words, t.w, size)}
        </text>
      </g>
    </>
  )
}
