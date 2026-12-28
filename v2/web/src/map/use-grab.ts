import { useEffect, useRef, useState, type RefObject } from 'react'
import type { Point } from './map'
import type { Camera } from './use-zoom'

/** What someone holds: a thing by its key, or a corner of a new area. */
export interface Grab {
  key: string
  from: Point
  to: Point
}

const point = (e: PointerEvent, el: HTMLElement, c: Camera): Point => {
  const at = el.getBoundingClientRect()
  return { x: (e.clientX - at.left - c.x) / c.scale, y: (e.clientY - at.top - c.y) / c.scale }
}

/** Dragging things on the map while it is edited, in the units of the
 * drawing. Whatever has `data-grab` can be held; with `area`, a drag that
 * begins anywhere draws one. */
export function useGrab(box: RefObject<HTMLElement>, camera: Camera, on: boolean, area: boolean, onDrop: (g: Grab) => void) {
  const [grab, setGrab] = useState<Grab | null>(null)
  const latest = useRef({ camera, onDrop })
  latest.current = { camera, onDrop }

  useEffect(() => {
    const el = box.current
    if (!el || !on) return
    let held: (Grab & { id: number; x: number; y: number; moved: boolean }) | null = null
    const down = (e: PointerEvent) => {
      if (e.button !== 0) return
      const key = area ? 'area' : e.target instanceof Element ? e.target.closest('[data-grab]')?.getAttribute('data-grab') : null
      if (!key) return
      const at = point(e, el, latest.current.camera)
      held = { key, from: at, to: at, id: e.pointerId, x: e.clientX, y: e.clientY, moved: false }
    }
    const move = (e: PointerEvent) => {
      if (held?.id !== e.pointerId) return
      if (!held.moved && Math.hypot(e.clientX - held.x, e.clientY - held.y) < 4) return
      if (!held.moved) el.setPointerCapture(e.pointerId)
      held = { ...held, moved: true, to: point(e, el, latest.current.camera) }
      setGrab({ key: held.key, from: held.from, to: held.to })
    }
    const up = (e: PointerEvent) => {
      if (held?.moved && e.type === 'pointerup') latest.current.onDrop({ key: held.key, from: held.from, to: held.to })
      held = null
      setGrab(null)
    }
    el.addEventListener('pointerdown', down)
    el.addEventListener('pointermove', move)
    el.addEventListener('pointerup', up)
    el.addEventListener('pointercancel', up)
    return () => {
      setGrab(null)
      el.removeEventListener('pointerdown', down)
      el.removeEventListener('pointermove', move)
      el.removeEventListener('pointerup', up)
      el.removeEventListener('pointercancel', up)
    }
  }, [box, on, area])
  return grab
}
