import { useCallback, useLayoutEffect, useRef, useState, type RefCallback } from 'react'
import { fitWidths, LEAST, moveBorder, savedWidths, saveWidths } from './column-widths'

const STEP = 16

/** Without columns that are hidden in a narrow window. */
const headsOf = (table: HTMLTableElement) => [...(table.tHead?.rows[0]?.cells ?? [])].filter((th) => th.getClientRects().length > 0)

/**
 * Column widths of a wide list: every value on one line, as wide as what is in
 * it. When that doesn't fit, the widest columns end in "…". People drag the
 * borders (`ColumnEdge`); that is remembered per `list` in this browser.
 *
 * Give the table the class `one-line` and this ref, its box all the width there
 * is, and each `<th>` that can be resized `data-col` and a `ColumnEdge` (`data-fixed`:
 * buttons, never cut). Widths are set on the elements: a drag that rendered the list each time would lag.
 */
export function useColumnWidths(list: string): RefCallback<HTMLTableElement> {
  const [table, setTable] = useState<HTMLTableElement | null>(null)
  const saved = useRef<{ list: string; widths: Record<string, number> }>()
  const drag = useRef<{ at: number; x: number; from: number[]; least: number[] } | null>(null)

  const set = useCallback((table: HTMLTableElement, widths: readonly number[] | null) => {
    table.style.tableLayout = widths ? 'fixed' : ''
    table.style.width = widths ? `${widths.reduce((a, b) => a + b, 0)}px` : ''
    headsOf(table).forEach((th, i) => {
      th.style.width = widths ? `${widths[i]}px` : ''
      const now = widths?.[i] ?? th.offsetWidth
      th.querySelector('[data-edge]')?.setAttribute('aria-valuenow', String(Math.round(now)))
    })
  }, [])

  /** The browser's own widths, and the least each column can do with. */
  const measure = useCallback((table: HTMLTableElement) => {
    set(table, null)
    const cells = headsOf(table)
    const own = cells.map((th) => th.getBoundingClientRect().width)
    // Boxes to tick and buttons can't be cut.
    const least = cells.map((th, i) => (th.dataset.col && th.dataset.fixed === undefined ? Math.min(own[i] ?? 0, LEAST) : (own[i] ?? 0)))
    return { cells, own, least }
  }, [set])

  const fit = useCallback(() => {
    const box = table?.parentElement
    if (!table || !box?.clientWidth || drag.current) return
    if (saved.current?.list !== list) saved.current = { list, widths: savedWidths(list) }
    const chosen = saved.current.widths
    const { cells, own, least } = measure(table)
    const dragged = cells.some((th) => chosen[th.dataset.col ?? ''])
    if (!dragged && table.offsetWidth <= box.clientWidth) return
    // A column that can't be cut doesn't grow either.
    const still = cells.map((th) => !th.dataset.col || th.dataset.fixed !== undefined)
    const kept = own.reduce((a, w, i) => a + (still[i] ? w : 0), 0)
    const free = cells.flatMap((_, i) => (still[i] ? [] : [i]))
    const fitted = fitWidths(
      free.map((i) => chosen[cells[i]?.dataset.col ?? ''] ?? own[i] ?? 0),
      free.map((i) => least[i] ?? 0),
      box.clientWidth - kept,
    )
    set(table, own.map((w, i) => (still[i] ? w : (fitted[free.indexOf(i)] ?? w))))
  }, [list, measure, set, table])

  // After every render: the rows, and with them the widths, may be new.
  useLayoutEffect(fit)

  useLayoutEffect(() => {
    const box = table?.parentElement
    if (!table || !box) return
    const watch = new ResizeObserver(fit)
    watch.observe(box)
    let gone = false
    void document.fonts.ready.then(() => !gone && fit())

    const now = () => headsOf(table).map((th) => th.getBoundingClientRect().width)
    const start = (edge: Element, x: number) => {
      const from = now()
      const { cells, least } = measure(table)
      set(table, from)
      drag.current = { at: cells.findIndex((th) => th.contains(edge)), x, from, least }
    }
    const move = (x: number) => {
      const d = drag.current
      if (d) set(table, moveBorder(d.from, d.least, d.at, x - d.x))
    }
    const end = () => {
      const d = drag.current
      drag.current = null
      if (!d) return
      const widths = now()
      if (widths.some((w, i) => Math.abs(w - (d.from[i] ?? 0)) >= 1)) {
        const chosen = { ...saved.current?.widths }
        headsOf(table).forEach((th, i) => th.dataset.col && th.dataset.fixed === undefined && (chosen[th.dataset.col] = Math.round(widths[i] ?? 0)))
        saved.current = { list, widths: chosen }
        saveWidths(list, chosen)
      }
      fit()
    }
    const usual = () => {
      saved.current = { list, widths: {} }
      saveWidths(list, null)
      fit()
    }
    const edgeOf = (e: Event) => (e.target instanceof Element ? e.target.closest('[data-edge]') : null)

    const down = (e: PointerEvent) => {
      const edge = edgeOf(e)
      if (!edge || e.button !== 0) return
      e.preventDefault()
      edge.setPointerCapture(e.pointerId)
      start(edge, e.clientX)
    }
    const drags = (e: PointerEvent) => move(e.clientX)
    const twice = (e: MouseEvent) => edgeOf(e) && usual()
    const key = (e: KeyboardEvent) => {
      const edge = edgeOf(e)
      const by = e.key === 'ArrowLeft' ? -STEP : e.key === 'ArrowRight' ? STEP : 0
      if (!edge || (!by && e.key !== 'Enter')) return
      e.preventDefault()
      if (!by) return usual()
      start(edge, 0)
      move(by)
      end()
    }
    /** What is cut off shows in full under the mouse. */
    const over = (e: MouseEvent) => {
      const td = e.target instanceof Element ? e.target.closest<HTMLElement>('td, tbody th') : null
      if (!td || !table.contains(td)) return
      const cut = [td, ...td.querySelectorAll<HTMLElement>('*')].some((el) => el.scrollWidth > el.clientWidth + 1 && getComputedStyle(el).overflowX !== 'visible')
      if (cut) td.title = td.innerText
      else td.removeAttribute('title')
    }
    table.addEventListener('pointerdown', down)
    table.addEventListener('pointermove', drags)
    table.addEventListener('pointerup', end)
    table.addEventListener('pointercancel', end)
    table.addEventListener('dblclick', twice)
    table.addEventListener('keydown', key)
    table.addEventListener('mouseover', over)
    return () => {
      gone = true
      watch.disconnect()
      table.removeEventListener('pointerdown', down)
      table.removeEventListener('pointermove', drags)
      table.removeEventListener('pointerup', end)
      table.removeEventListener('pointercancel', end)
      table.removeEventListener('dblclick', twice)
      table.removeEventListener('keydown', key)
      table.removeEventListener('mouseover', over)
    }
  }, [fit, list, measure, set, table])

  return setTable
}
