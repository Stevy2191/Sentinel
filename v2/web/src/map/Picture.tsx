import { memo, useMemo, type KeyboardEvent, type RefObject } from 'react'
import { cx } from '../ui'
import type { Tone } from '../status/states'
import { boxLook, count, cut, cutName, deviceLook, fitting, inOrder, isDown, lineLook, pathOf, width, worstTone, type BoxLook, type Chosen, type LineLook, type MapDevice, type MapView, type NetworkMap, type Node, type Rect } from './map'
import type { Camera } from './use-zoom'

const STROKE: Record<Tone, string> = { ok: 'stroke-ok', warn: 'stroke-warn', crit: 'stroke-crit', unkn: 'stroke-unkn', muted: 'stroke-muted' }
const FILL: Record<Tone, string> = { ok: 'fill-ok', warn: 'fill-warn', crit: 'fill-crit', unkn: 'fill-unkn', muted: 'fill-muted' }
const DASH = { broken: '6 5', guess: '2 4' }
const TIER_NAMES = { internet: 'INTERNET', edge: 'EDGE', core: 'CORE', distribution: 'DISTRIBUTION', access: 'ACCESS' }

/** So many pixels high on the screen, and never more than `most` units, which
 * is what there is room for. */
const sized = (pixels: number, scale: number, most: number) => Math.min(most, pixels / scale)

/** What can still be read. Further away, a site is one box with its name. */
type Level = 'all' | 'names' | 'far'
const levelOf = (scale: number): Level => (scale >= 0.65 ? 'all' : scale >= 0.5 ? 'names' : 'far')

export interface PictureProps {
  map: NetworkMap
  view: MapView
  camera: Camera
  /** The box around it. */
  box: RefObject<HTMLDivElement>
  dragging: boolean
  chosen: Chosen
  /** What the search found; null when nobody searches. */
  found: Set<number> | null
  onChoose: (chosen: Chosen) => void
  onSite: (rect: Rect) => void
}

/** The map as it was laid out on the server, in the colors of right now. */
export function Picture({ map, view, camera, box, dragging, chosen, found, onChoose, onSite }: PictureProps) {
  const level = levelOf(camera.scale)
  // The size of words follows the zoom in steps, so that dragging and small
  // moves draw nothing again.
  const step = camera.scale >= 1 ? 1 : Math.floor(camera.scale * 20) / 20
  return (
    <div ref={box} className={cx('relative h-full min-h-0 w-full touch-none select-none overflow-hidden', dragging ? 'cursor-grabbing' : 'cursor-grab')}>
      <svg width="100%" height="100%" role="group" aria-label={`Map of ${map.name}`} className="block text-fg" onClick={(e) => e.target === e.currentTarget && onChoose(null)}>
        <g transform={`translate(${camera.x} ${camera.y}) scale(${camera.scale})`}>
          <Drawn map={map} view={view} level={level} scale={step} chosen={chosen} found={found} onChoose={onChoose} onSite={onSite} />
        </g>
      </svg>
    </div>
  )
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

type DrawnProps = Pick<PictureProps, 'map' | 'view' | 'chosen' | 'found' | 'onChoose' | 'onSite'> & { level: Level; scale: number }

const Drawn = memo(function Drawn({ map, view, level, scale, chosen, found, onChoose, onSite }: DrawnProps) {
  const { drawing: d } = map
  const devices = useMemo(() => new Map(map.devices.map((x) => [x.id, x])), [map.devices])
  const looks = useMemo(() => {
    const links = new Map(map.links.map((l) => [l.id, l]))
    return d.lines.map((l) => lineLook(l.links.flatMap((id) => links.get(id) ?? []), view.color, map.now))
  }, [d.lines, map.links, map.now, view.color])
  const groups = useMemo(() => inOrder(d.lines, looks), [d.lines, looks])
  const has = (n: Node) => chosen !== null && 'device' in chosen && n.devices.includes(chosen.device)
  const names = new Map(map.sites.map((s) => [s.id, s.name]))
  const frames = d.frames.map((f) => {
    const own = map.devices.filter((x) => x.site_id === f.site)
    return { ...f, own, name: (f.site !== null && names.get(f.site)) || 'No site', down: own.filter(isDown).length }
  })
  // The same size for every site.
  const site = Math.max(9 / scale, Math.min(14 / scale, ...frames.map((f) => Math.min(f.rect.h / 3, (f.rect.w * 0.9) / width(f.name, 1)))))
  const label = (i: number) => {
    const l = d.lines[i]
    const [a, b] = l ? [d.nodes[l.from], d.nodes[l.to]] : []
    return [a, b].map((n) => n && boxLook(n, devices, view, map.now).name).join(' to ')
  }
  return (
    <g fontFamily="inherit">
      {frames.map((f) => (
        <rect key={`frame ${f.site}`} x={f.rect.x} y={f.rect.y} width={f.rect.w} height={f.rect.h} rx={12} pointerEvents="none" className={cx('fill-bg', f.down > 0 ? 'stroke-crit/60' : 'stroke-line')} />
      ))}
      {level !== 'far' && <Captions map={map} size={sized(10, scale, 13)} />}
      {groups.map((g) => (
        <g key={g.join()} className={cx(found && 'opacity-40')}>
          {/* What a line crosses gets a gap, but not those of its own trunk. */}
          {g.map((i) => (
            <path key={i} d={pathOf(d.lines[i]?.path ?? [])} fill="none" className="stroke-bg" strokeWidth={7} strokeLinejoin="round" />
          ))}
          {g.map((i) => (
            <LineShape key={i} path={pathOf(d.lines[i]?.path ?? [])} look={looks[i]} thin={Boolean(d.lines[i]?.standby || d.lines[i]?.pair)} scale={scale} />
          ))}
        </g>
      ))}
      {d.lines.map((l, i) => {
        const id = l.links[0]
        if (id === undefined) return null
        const words = looks[i]?.words[0]
        const on = chosen !== null && 'link' in chosen && l.links.includes(chosen.link)
        return (
          <g key={id} {...press(() => onChoose({ link: id }))} aria-label={`Link ${label(i)}${words ? `, ${words}` : ''}`} aria-pressed={on} className="group cursor-pointer outline-none">
            <title>{`${label(i)}${words ? `\n${words}` : ''}`}</title>
            <path d={pathOf(l.path)} fill="none" stroke="transparent" strokeWidth={14} pointerEvents="stroke" />
            <path d={pathOf(l.path)} fill="none" strokeWidth={9} strokeLinejoin="round" className={cx('stroke-brand/40 group-hover:opacity-100 group-focus-visible:opacity-100', on ? 'opacity-100' : 'opacity-0')} />
          </g>
        )
      })}
      {level === 'all' && !found && d.lines.map((l, i) => l.label && looks[i] && <Words key={l.links[0]} at={l.label} look={looks[i]} size={sized(10, scale, 12)} plain={l.standby || l.pair} pair={l.pair} />)}
      {level !== 'far' &&
        frames.map((f) => (
          <text key={`title ${f.site}`} x={f.title.x} y={f.title.y + 13} fontSize={sized(11, scale, 14)} fontWeight={600} className="fill-muted">
            {titleOf(f.name, f.own, f.title.w, sized(11, scale, 14))}
          </text>
        ))}
      {d.nodes.map((n) => {
        const id = n.devices[0]
        if (id === undefined) return null
        const look = boxLook(n, devices, view, map.now)
        const faint = found !== null && !n.devices.some((x) => found.has(x))
        const shape = <Box node={n} look={look} level={level} scale={scale} on={has(n)} />
        if (id < 0) {
          return (
            <g key={id} className={cx(faint && 'opacity-30')}>
              <title>{look.full}</title>
              {shape}
            </g>
          )
        }
        return (
          <g key={id} {...press(() => onChoose({ device: id }))} aria-label={look.full} aria-pressed={has(n)} className={cx('group cursor-pointer outline-none', faint && 'opacity-30')}>
            <title>{look.full}</title>
            {shape}
          </g>
        )
      })}
      {level === 'far' && !found && frames.map((f) => <Site key={`site ${f.site}`} rect={f.rect} name={f.name} own={f.own} size={site} scale={scale} onOpen={() => onSite(f.rect)} />)}
    </g>
  )
})

/** With how many devices it has, where there is room. */
function titleOf(site: string, own: MapDevice[], room: number, size: number): string {
  const name = site.toUpperCase()
  // Capitals are wider.
  const wide = size * 1.2
  return fitting([`${name} · ${count(own.length, 'device')}`, `${name} · ${own.length}`], room, wide) ?? cut(name, room, wide)
}

function Captions({ map, size }: { map: NetworkMap; size: number }) {
  return map.drawing.captions.map((c) => (
    <text key={`${c.rect.x} ${c.rect.y}`} x={c.rect.x} y={c.rect.y + 12} fontSize={size} fontWeight={600} className="fill-muted/80">
      {c.caption === 'not_linked' ? 'NOT LINKED' : TIER_NAMES[c.caption.tier]}
    </text>
  ))
}

function LineShape({ path, look, thin, scale }: { path: string; look: LineLook | undefined; thin: boolean; scale: number }) {
  if (!look) return null
  const dash = thin ? DASH.broken : look.dash ? DASH[look.dash] : undefined
  // From far away, a line stays wide enough to see its color.
  const wide = (thin ? 1.5 : 3) * (scale < 0.5 ? 0.5 / scale : 1)
  const tone = thin && look.tone === 'ok' ? 'muted' : look.tone
  return (
    <>
      {/* What is under a dashed line does not shine through. */}
      {dash && <path d={path} fill="none" className="stroke-bg" strokeWidth={wide + 2 / Math.min(1, scale)} strokeLinejoin="round" />}
      <path d={path} fill="none" className={STROKE[tone]} strokeWidth={wide} strokeLinejoin="round" strokeDasharray={dash} />
    </>
  )
}

function Words({ at, look, size, plain, pair }: { at: Rect; look: LineLook; size: number; plain: boolean; pair: boolean }) {
  const words = pair ? 'HA' : fitting(look.words, at.w - 8, size)
  if (!words) return null
  return (
    <g pointerEvents="none">
      <rect x={at.x} y={at.y} width={at.w} height={at.h} rx={at.h / 2} className="fill-surface stroke-line" />
      <text x={at.x + at.w / 2} y={at.y + at.h / 2 + size * 0.36} fontSize={size} textAnchor="middle" className={plain ? 'fill-muted' : FILL[look.tone]}>
        {words}
      </text>
    </g>
  )
}

function Box({ node, look, level, scale, on }: { node: Node; look: BoxLook; level: Level; scale: number; on: boolean }) {
  const r = node.rect
  const cloud = (node.devices[0] ?? 0) < 0
  const folded = node.devices.length > 1
  const down = look.tone === 'crit'
  const middle = r.x + r.w / 2
  const more = level === 'all' ? look.more : ''
  // Status is never color alone; when it is small, only trouble has a sign.
  const icon = level === 'all' || look.tone !== 'ok' ? look.icon || (folded && look.tone !== 'ok' && look.tone !== 'muted' ? '!' : '') : ''
  const name = level === 'far' ? icon : [icon, look.name].filter(Boolean).join(' ')
  // Smaller before it is shortened, as long as it can be read.
  const large = level === 'far' ? sized(12, scale, r.h * 0.6) : sized(12, scale, more ? 14 : 18)
  const size = Math.max(Math.min(large, (r.w - 10) / width(name || ' ', 1)), sized(9, scale, large))
  const second = sized(10, scale, 12)
  const words = cutName(name, r.w - 10, size)
  const y = r.y + r.h / 2
  return (
    <>
      <rect x={r.x - 4} y={r.y - 4} width={r.w + 8} height={r.h + 8} rx={cloud ? (r.h + 8) / 2 : 11} strokeWidth={2} className={cx('fill-none stroke-brand group-focus-visible:opacity-100', on ? 'opacity-100' : 'opacity-0 group-hover:opacity-50')} />
      {/* So that lines end at the box, whatever its tint. */}
      <rect x={r.x} y={r.y} width={r.w} height={r.h} rx={cloud ? r.h / 2 : 8} className="fill-surface" />
      <rect
        x={r.x}
        y={r.y}
        width={r.w}
        height={r.h}
        rx={cloud ? r.h / 2 : 8}
        strokeWidth={(down ? 2 : 1.2) / Math.min(1, scale)}
        strokeDasharray={folded ? '4 3' : undefined}
        className={cx(cloud ? 'fill-brand/15 stroke-brand' : STROKE[look.tone], !cloud && (down ? 'fill-crit/20' : 'fill-transparent'))}
      />
      <text x={middle} y={more ? y - 3 : y + size * 0.35} fontSize={size} fontWeight={down ? 600 : 500} textAnchor="middle" className="fill-fg">
        {words}
      </text>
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
  return (
    <g {...press(onOpen)} aria-label={`${name}, ${count(own.length, 'device')}${down > 0 ? `, ${down} down` : ''}`} className="group cursor-pointer outline-none">
      <title>{name}</title>
      <rect x={r.x} y={r.y} width={r.w} height={r.h} rx={12} className="fill-surface" />
      <rect x={r.x} y={r.y} width={r.w} height={r.h} rx={12} strokeWidth={1.5 / scale} className={cx(STROKE[tone], down > 0 ? 'fill-crit/20' : 'fill-transparent', 'group-hover:fill-brand/10 group-focus-visible:stroke-brand')} />
      <text x={r.x + r.w / 2} y={y} fontSize={size} fontWeight={600} textAnchor="middle" className="fill-fg">
        {cut(name, r.w * 0.95, size)}
      </text>
      <text x={r.x + r.w / 2} y={y + size * 1.1} fontSize={size * 0.8} textAnchor="middle" className={down > 0 ? 'fill-crit' : 'fill-muted'}>
        {more}
      </text>
    </g>
  )
}
