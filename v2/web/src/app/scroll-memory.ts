import { useEffect, useLayoutEffect, useRef, type RefObject } from 'react'
import { useLocation, useNavigationType } from 'react-router'

/** How long a page may take to have its rows again. */
const PATIENCE_MS = 3000

/** Where a box is in the page: its place among its siblings, all the way up. */
export function pathOf(el: Element, root: Element): string | null {
  const steps: number[] = []
  for (let at = el; at !== root; ) {
    const up = at.parentElement
    if (!up) return null
    steps.unshift(Array.prototype.indexOf.call(up.children, at))
    at = up
  }
  return steps.join('/')
}

export function atPath(path: string, root: Element): Element | undefined {
  let at: Element | undefined = root
  for (const step of path === '' ? [] : path.split('/')) at = at?.children[Number(step)]
  return at
}

/** Going back shows a page scrolled as it was left: the page itself and every
 * list that scrolls inside it. */
export function useScrollMemory(root: RefObject<HTMLElement | null>): void {
  const { key, pathname } = useLocation()
  const how = useNavigationType()
  const seen = useRef(new Map<string, Map<string, number>>())
  const now = useRef({ key, pathname })
  const restoring = useRef(false)

  useLayoutEffect(() => {
    const before = now.current
    now.current = { key, pathname }
    // Another filter or tab is a new address, but nothing has scrolled.
    const kept = seen.current.get(before.key)
    if (how !== 'POP' && before.key !== key && before.pathname === pathname && kept) seen.current.set(key, new Map(kept))
  }, [key, pathname, how])

  useEffect(() => {
    const el = root.current
    if (!el) return
    const note = (e: Event) => {
      if (restoring.current || !(e.target instanceof Element)) return
      const path = pathOf(e.target, el)
      if (path === null) return
      const places = seen.current.get(now.current.key) ?? new Map<string, number>()
      places.set(path, e.target.scrollTop)
      seen.current.set(now.current.key, places)
    }
    // Scrolling does not bubble; capturing hears the boxes inside too.
    el.addEventListener('scroll', note, { capture: true, passive: true })
    return () => el.removeEventListener('scroll', note, { capture: true })
  }, [root])

  useEffect(() => {
    const el = root.current
    const left = new Map([...(seen.current.get(key) ?? [])].filter(([, top]) => top > 0))
    if (how !== 'POP' || !el || left.size === 0) return
    restoring.current = true
    const until = performance.now() + PATIENCE_MS
    let frame = 0
    const stop = () => {
      cancelAnimationFrame(frame)
      restoring.current = false
      for (const e of ['wheel', 'touchstart', 'pointerdown', 'keydown']) window.removeEventListener(e, stop)
    }
    const step = () => {
      const late = performance.now() > until
      for (const [path, top] of left) {
        const box = atPath(path, el)
        // Its rows may still be on their way.
        if (!box || (!late && box.scrollHeight - box.clientHeight < top)) continue
        box.scrollTop = top
        left.delete(path)
      }
      if (left.size > 0 && !late) frame = requestAnimationFrame(step)
      // One frame more: these moves are heard as scrolling as well.
      else frame = requestAnimationFrame(stop)
    }
    // Whoever scrolls or clicks meanwhile is not moved.
    for (const e of ['wheel', 'touchstart', 'pointerdown', 'keydown']) window.addEventListener(e, stop, { passive: true })
    frame = requestAnimationFrame(step)
    return stop
  }, [key, how, root])
}
