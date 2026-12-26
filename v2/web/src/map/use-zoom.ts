import { useCallback, useEffect, useRef, useState, type RefObject } from 'react'
import type { Point, Rect } from './map'

/** Drawing units are pixels at a scale of 1. */
export interface Camera extends Point {
  scale: number
}

const PAD = 12
const MOST = 2.5
/** Small maps are not blown up. */
const FIT_MOST = 1.25

/** All of it, in the middle. */
export function fitted(size: { w: number; h: number }, of: Rect, most = FIT_MOST, pad = PAD, doubles = false): Camera {
  const scale = Math.min((size.w - 2 * pad) / of.w, (size.h - 2 * pad) / of.h, most)
  const fits = Number.isFinite(scale) && scale > 0 ? scale : 1
  const s = doubles ? 2 ** Math.floor(Math.log2(fits)) : fits
  return { scale: s, x: size.w / 2 - (of.x + of.w / 2) * s, y: size.h / 2 - (of.y + of.h / 2) * s }
}

/** Closer or further, with the point `at` staying where it is. */
export function zoomed(c: Camera, by: number, at: Point, least: number, most = MOST): Camera {
  const scale = Math.min(most, Math.max(Math.min(least, c.scale), c.scale * by))
  const k = scale / c.scale
  return { scale, x: at.x - (at.x - c.x) * k, y: at.y - (at.y - c.y) * k }
}

/** The same part, but no smaller than `least`: then it starts at the top. */
export function atLeast(c: Camera, size: { w: number }, of: Rect, least: number, pad = PAD): Camera {
  if (c.scale >= least) return c
  return { scale: least, x: size.w / 2 - (of.x + of.w / 2) * least, y: pad - of.y * least }
}

/** Two fingers: what was between them stays there. */
export function pinched(c: Camera, from: [Point, Point], to: [Point, Point], least: number, most = MOST): Camera {
  const apart = ([a, b]: [Point, Point]) => Math.max(1, Math.hypot(a.x - b.x, a.y - b.y))
  const middle = ([a, b]: [Point, Point]) => ({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 })
  const [m, n] = [middle(from), middle(to)]
  const z = zoomed(c, apart(to) / apart(from), m, least, most)
  return { ...z, x: z.x + n.x - m.x, y: z.y + n.y - m.y }
}

/** A drawing that nobody moves: all of it, in the middle of its box. */
export function useFitted(box: RefObject<HTMLElement>, w: number, h: number, most?: number): Camera {
  const [size, setSize] = useState({ w: 0, h: 0 })
  useEffect(() => {
    const el = box.current
    if (!el) return
    const seen = new ResizeObserver(() => setSize({ w: el.clientWidth, h: el.clientHeight }))
    seen.observe(el)
    return () => seen.disconnect()
  }, [box])
  return fitted(size, { x: 0, y: 0, w, h }, most)
}

export interface ZoomLimits {
  least: number
  most: number
  /** The closest that Fit goes, and the room it leaves around. */
  fit: number
  pad: number
  /** Fit chooses 1, 2, 4, 8 and so on: pictures are sharp at those. */
  doubles: boolean
}

/** Zoom and pan of a drawing in its box. Until someone moves it, all of it
 * shows, whatever its size and that of the box. `held`: this press is for
 * something else. */
export function useZoom(box: RefObject<HTMLElement>, w: number, h: number, held?: (e: PointerEvent) => boolean, limits?: ZoomLimits) {
  const [size, setSize] = useState({ w: 0, h: 0 })
  const [camera, setCamera] = useState<Camera | null>(null)
  const [dragging, setDragging] = useState(false)
  const moved = useRef(false)
  const fit = (of: Rect) => fitted(size, of, limits?.fit, limits?.pad, limits?.doubles)
  const all = fit({ x: 0, y: 0, w, h })
  const now = camera ?? all
  const latest = useRef({ now, all, held, limits, fit, size })
  latest.current = { now, all, held, limits, fit, size }

  const zoom = useCallback((by: number, at?: Point) => {
    const el = box.current
    const { now, all, limits } = latest.current
    setCamera(zoomed(now, by, at ?? { x: (el?.clientWidth ?? 0) / 2, y: (el?.clientHeight ?? 0) / 2 }, Math.min(all.scale, limits?.least ?? 1), limits?.most))
  }, [box])

  /** The click at the end of a drag chooses nothing. */
  const dragged = useCallback(() => moved.current, [])
  /** Shows this part, as large as it fits, and at least so large. */
  const look = useCallback((at: Rect, least = 0) => setCamera(atLeast(latest.current.fit(at), latest.current.size, at, least)), [])

  useEffect(() => {
    const el = box.current
    if (!el) return
    const seen = new ResizeObserver(() => setSize({ w: el.clientWidth, h: el.clientHeight }))
    seen.observe(el)
    // Pinching, or the wheel with Ctrl: without it, the page scrolls.
    const wheel = (e: WheelEvent) => {
      if (!e.ctrlKey && !e.metaKey) return
      e.preventDefault()
      const at = el.getBoundingClientRect()
      zoom(Math.exp(-Math.max(-60, Math.min(60, e.deltaY)) / 120), { x: e.clientX - at.left, y: e.clientY - at.top })
    }
    let from: (Point & { camera: Camera; id: number }) | null = null
    // Where the fingers are, in the box, and where a pinch started.
    const fingers = new Map<number, Point>()
    let pinch: { camera: Camera; at: [Point, Point] } | null = null
    const inBox = (e: PointerEvent) => {
      const r = el.getBoundingClientRect()
      return { x: e.clientX - r.left, y: e.clientY - r.top }
    }
    const two = (): [Point, Point] | null => {
      const [a, b] = [...fingers.values()]
      return a && b ? [a, b] : null
    }
    const down = (e: PointerEvent) => {
      if (e.button !== 0) return
      if (fingers.size === 0) moved.current = false
      if (latest.current.held?.(e)) return
      if (e.pointerType === 'touch') {
        fingers.set(e.pointerId, inBox(e))
        const at = fingers.size === 2 && two()
        if (at) {
          pinch = { camera: latest.current.now, at }
          from = null
          moved.current = true
          for (const id of fingers.keys()) el.setPointerCapture(id)
          setDragging(true)
        }
        if (fingers.size > 1) return
      }
      from = { x: e.clientX, y: e.clientY, camera: latest.current.now, id: e.pointerId }
    }
    const move = (e: PointerEvent) => {
      if (fingers.has(e.pointerId)) fingers.set(e.pointerId, inBox(e))
      const to = pinch && two()
      if (pinch && to) {
        const { all, limits } = latest.current
        setCamera(pinched(pinch.camera, pinch.at, to, Math.min(all.scale, limits?.least ?? 1), limits?.most))
        return
      }
      if (from?.id !== e.pointerId) return
      const [dx, dy] = [e.clientX - from.x, e.clientY - from.y]
      if (!moved.current && Math.hypot(dx, dy) < 4) return
      if (!moved.current) {
        moved.current = true
        el.setPointerCapture(e.pointerId)
        setDragging(true)
      }
      setCamera({ ...from.camera, x: from.camera.x + dx, y: from.camera.y + dy })
    }
    const up = (e: PointerEvent) => {
      fingers.delete(e.pointerId)
      pinch = null
      from = null
      setDragging(false)
    }
    el.addEventListener('wheel', wheel, { passive: false })
    el.addEventListener('pointerdown', down)
    el.addEventListener('pointermove', move)
    el.addEventListener('pointerup', up)
    el.addEventListener('pointercancel', up)
    return () => {
      seen.disconnect()
      el.removeEventListener('wheel', wheel)
      el.removeEventListener('pointerdown', down)
      el.removeEventListener('pointermove', move)
      el.removeEventListener('pointerup', up)
      el.removeEventListener('pointercancel', up)
    }
  }, [box, zoom])

  return {
    camera: now,
    size,
    ready: size.w > 0,
    dragging,
    dragged,
    zoom,
    fit: () => setCamera(null),
    look,
    /** Brings it into the middle, at a size that can be read. The panel at
     * the right covers `right` pixels. */
    center: (at: Rect, right = 0) => {
      const scale = Math.max(now.scale, 0.9)
      setCamera({ scale, x: (size.w - right) / 2 - (at.x + at.w / 2) * scale, y: size.h / 2 - (at.y + at.h / 2) * scale })
    },
    /** Moves the drawing only as far as it takes to see it beside the panel. */
    reveal: (at: Rect, right: number) => {
      const over = now.x + (at.x + at.w) * now.scale + PAD - (size.w - right)
      if (over > 0) setCamera({ ...now, x: Math.max(now.x - over, PAD - at.x * now.scale) })
    },
  }
}
