import { useEffect, useRef } from 'react'
import { cx } from '../ui'
import { pathOf } from './bend'
import { PERIOD, PITCH, dotsOf, rowsOf, speedOf, strength, type Dots, type Flow } from './flow'
import type { LineLook, Rect } from './map'
import type { Camera } from './use-zoom'

const COLOR: Record<LineLook['tone'], string> = { ok: '--ok', warn: '--warn', crit: '--crit', unkn: '--unkn', muted: '--muted', drawn: '--brand' }

/** Milliseconds between two pictures: 30 a second are smooth enough. */
const EVERY = 33
/** Of the time, at most so much goes into drawing: a slow computer gets fewer
 * pictures, not a slow page. */
const SHARE = 0.2
/** So long until dots have a new speed. */
const EASE = 800

interface StreamProps {
  flows: Flow[]
  camera: Camera
  /** Left out, as something stands there that can be read. */
  holes: Rect[]
  faint?: boolean
}

interface Row {
  path: Path2D
  dots: Array<Dots & { color: string }>
  /** 1: along the path. */
  way: 1 | -1
  /** How far it moves in a second. */
  speed: number
  key: string
}

interface Drawn {
  flow: Flow
  bed: Path2D
  /** The color that has the most of the traffic. */
  most: string
  box: { left: number; top: number; right: number; bottom: number }
  rows: Row[]
}

function drawn(flow: Flow): Drawn {
  const count = rowsOf(flow)
  const all = count.forward + count.back
  const width = all * PITCH
  const rows = Array.from({ length: all }, (_, i): Row => {
    const forward = i < count.forward
    const bps = forward ? flow.forward : flow.back
    const dots = dotsOf(bps, flow.mix.map((m) => (forward ? m.forward : m.back)))
    return { path: new Path2D(pathOf(flow.path, (i - (all - 1) / 2) * PITCH, flow.narrow)), dots: dots.map((d, n) => ({ ...d, color: COLOR[flow.mix[n]?.tone ?? 'muted'] })).filter((d) => d.dash.length > 0), way: forward ? 1 : -1, speed: speedOf(bps), key: `${flow.key} ${forward ? i : `back ${i - count.forward}`}` }
  })
  const [xs, ys] = [flow.path.map((p) => p.x), flow.path.map((p) => p.y)]
  // All rows, each with its width, are what the dots lie on.
  const bed = new Path2D()
  for (const r of rows) bed.addPath(r.path)
  const [most] = [...flow.mix].sort((a, b) => b.forward + b.back - a.forward - a.back)
  return { flow, most: COLOR[most?.tone ?? 'muted'], bed, rows, box: { left: Math.min(...xs) - width, top: Math.min(...ys) - width, right: Math.max(...xs) + width, bottom: Math.max(...ys) + width } }
}

/** Traffic as moving dots on top of the lines of a map. One canvas draws all
 * of it: animating each line of a large map would keep a computer busy. */
export function Stream({ flows, camera, holes, faint }: StreamProps) {
  const canvas = useRef<HTMLCanvasElement>(null)
  const latest = useRef<{ lines: Drawn[]; camera: Camera; holes: Rect[] }>({ lines: [], camera, holes })
  /** Where each row is, and how fast: both live on when new numbers come. */
  const rows = useRef(new Map<string, { at: number; speed: number }>())
  const redraw = useRef<() => void>(() => undefined)

  useEffect(() => {
    latest.current.lines = flows.map(drawn)
    const keys = new Set(latest.current.lines.flatMap((l) => l.rows.map((r) => r.key)))
    for (const key of rows.current.keys()) if (!keys.has(key)) rows.current.delete(key)
    redraw.current()
  }, [flows])
  useEffect(() => {
    latest.current = { ...latest.current, camera, holes }
    redraw.current()
  }, [camera, holes])

  useEffect(() => {
    const el = canvas.current
    const ink = el?.getContext('2d')
    if (!el || !ink) return
    const less = window.matchMedia('(prefers-reduced-motion: reduce)')
    let colors = new Map<string, string>()
    const readColors = () => {
      const style = getComputedStyle(document.documentElement)
      colors = new Map(['--bg', ...Object.values(COLOR)].map((name) => [name, style.getPropertyValue(name).trim()]))
    }
    const color = (name: string, part = 1) => `rgb(${colors.get(name)} / ${part})`
    const draw = (passed: number) => {
      const { lines, camera: c, holes } = latest.current
      const sharp = Math.min(2, window.devicePixelRatio || 1)
      const [w, h] = [el.clientWidth, el.clientHeight]
      const [across, down] = [Math.round(w * sharp), Math.round(h * sharp)]
      if (el.width !== across) el.width = across
      if (el.height !== down) el.height = down
      ink.setTransform(1, 0, 0, 1, 0, 0)
      ink.clearRect(0, 0, across, down)
      ink.setTransform(c.scale * sharp, 0, 0, c.scale * sharp, c.x * sharp, c.y * sharp)
      ink.lineJoin = 'miter'
      const seen = { left: -c.x / c.scale, top: -c.y / c.scale, right: (w - c.x) / c.scale, bottom: (h - c.y) / c.scale }
      for (const { flow, bed, most, box, rows: own } of lines) {
        if (box.right < seen.left || box.left > seen.right || box.bottom < seen.top || box.top > seen.bottom) continue
        ink.setLineDash([])
        ink.strokeStyle = color('--bg')
        ink.lineWidth = PITCH + 2
        ink.stroke(bed)
        ink.strokeStyle = color(most, 0.12 + 0.2 * strength(Math.max(flow.forward, flow.back)))
        ink.lineWidth = PITCH
        ink.stroke(bed)
        ink.lineWidth = PITCH - 1
        for (const r of own) {
          let now = rows.current.get(r.key)
          if (!now) {
            // Not all rows begin with the same dots.
            now = { at: (r.key.length * 31 + rows.current.size * 47) % PERIOD, speed: r.speed }
            rows.current.set(r.key, now)
          }
          now.speed += (r.speed - now.speed) * Math.min(1, passed / EASE)
          now.at = (now.at + (r.way * now.speed * passed) / 1000 + PERIOD) % PERIOD
          for (const d of r.dots) {
            ink.strokeStyle = color(d.color)
            ink.setLineDash(d.dash)
            ink.lineDashOffset = -now.at - d.at
            ink.stroke(r.path)
          }
        }
      }
      for (const r of holes) ink.clearRect(r.x, r.y, r.w, r.h)
    }
    let frame = 0
    let last = 0
    let wait = EVERY
    const step = (time: number) => {
      frame = requestAnimationFrame(step)
      // A bit early is better than one picture later.
      if (time - last < wait - 4) return
      const passed = Math.min(250, time - last)
      last = time
      const begin = performance.now()
      draw(passed)
      wait = Math.max(EVERY, 0.8 * wait + 0.2 * Math.min(500, (performance.now() - begin) / SHARE))
    }
    const begin = () => {
      cancelAnimationFrame(frame)
      // Moving the map moves the dots with it, at once.
      redraw.current = () => draw(0)
      if (less.matches) draw(0)
      else frame = requestAnimationFrame(step)
    }
    const themed = new MutationObserver(() => {
      readColors()
      draw(0)
    })
    const size = new ResizeObserver(() => draw(0))
    readColors()
    begin()
    themed.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] })
    size.observe(el)
    less.addEventListener('change', begin)
    return () => {
      cancelAnimationFrame(frame)
      themed.disconnect()
      size.disconnect()
      less.removeEventListener('change', begin)
      redraw.current = () => undefined
    }
  }, [])

  return <canvas ref={canvas} aria-hidden data-moving={flows.length} className={cx('pointer-events-none absolute inset-0 h-full w-full', faint && 'opacity-40')} />
}
