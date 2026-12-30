import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react'
import { useSavedGraphs } from '../../graphs/graphs'
import { cx } from '../../ui'
import { COLUMNS, GAP, ROW, topicOf, type PageBox } from './boxes'
import { Contents, type ContentsProps } from './Contents'
import { useTitles } from './data'
import { move, nudge, resize } from './grid'
import { GRID, PLACE, placeOf, TILE } from './look'
import { Frame } from './PageGrid'

/** With a key that stays while it is moved. */
export type EditBox = PageBox & { key: number }

interface Drag {
  key: number
  how: 'move' | 'size'
  /** Where the pointer was, on the grid. */
  from: { x: number; y: number }
  /** How far it is from there. */
  by: { x: number; y: number }
  /** How the page is when it is let go now. */
  then: EditBox[]
}

interface EditGridProps extends Omit<ContentsProps, 'box'> {
  boxes: EditBox[]
  onChange: (boxes: EditBox[]) => void
  /** Just added: it is brought into view. */
  added: number | null
}

const ARROWS: Record<string, [number, number]> = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }

/** The boxes of a page while it is changed: drag a box by its handle to move
 * it, or by its corner to resize it. The arrow keys do both too. */
export function EditGrid({ boxes, onChange, added, ...rest }: EditGridProps) {
  const grid = useRef<HTMLDivElement>(null)
  const titleOf = useTitles()
  const [drag, setDrag] = useState<Drag | null>(null)
  const [said, setSaid] = useState('')

  useEffect(() => {
    if (added !== null) grid.current?.querySelector(`[data-box="${added}"]`)?.scrollIntoView({ block: 'nearest', behavior: 'smooth' })
  }, [added])

  const say = (all: EditBox[], key: number) => {
    const b = all.find((x) => x.key === key)
    if (b) setSaid(`${titleOf(b)}: column ${b.x + 1}, row ${b.y + 1}, ${b.w} wide, ${b.h} high.`)
  }
  const place = (e: PointerEvent) => {
    const r = grid.current?.getBoundingClientRect()
    return { x: e.clientX - (r?.left ?? 0), y: e.clientY - (r?.top ?? 0) }
  }
  const start = (key: number, how: Drag['how']) => (e: PointerEvent<HTMLElement>) => {
    if (e.button !== 0) return
    e.currentTarget.setPointerCapture(e.pointerId)
    setDrag({ key, how, from: place(e), by: { x: 0, y: 0 }, then: boxes })
  }
  const on = (e: PointerEvent<HTMLElement>) => {
    if (!drag || !grid.current) return
    const p = place(e)
    const by = { x: p.x - drag.from.x, y: p.y - drag.from.y }
    const at = boxes.findIndex((b) => b.key === drag.key)
    const box = boxes[at]
    if (!box) return
    const column = (grid.current.clientWidth + GAP) / COLUMNS
    // It stays within the page, and does not go under the menu.
    if (drag.how === 'move') by.x = Math.max(-box.x * column, Math.min((COLUMNS - box.x - box.w) * column, by.x))
    const dx = Math.round(by.x / column)
    const dy = Math.round(by.y / (ROW + GAP))
    const then = drag.how === 'move' ? move(boxes, at, { x: box.x + dx, y: box.y + dy }) : resize(boxes, at, { w: box.w + dx, h: box.h + dy })
    setDrag({ ...drag, by, then: then as EditBox[] })
    // Near an edge of the window the page goes along.
    const edge = e.clientY > window.innerHeight - 48 ? 1 : e.clientY < 96 ? -1 : 0
    if (edge) (grid.current.closest('main') ?? document.scrollingElement)?.scrollBy(0, edge * 16)
  }
  const drop = () => {
    if (!drag) return
    onChange(drag.then)
    say(drag.then, drag.key)
    setDrag(null)
  }
  const keys = (at: number, how: Drag['how']) => (e: KeyboardEvent) => {
    if (e.key === 'Escape' && drag) return setDrag(null)
    const arrow = ARROWS[e.key]
    const box = boxes[at]
    if (!arrow || !box) return
    e.preventDefault()
    const next = (how === 'move' ? nudge(boxes, at, ...arrow) : resize(boxes, at, { w: box.w + arrow[0], h: box.h + arrow[1] })) as EditBox[]
    onChange(next)
    say(next, box.key)
  }
  const handlers = (key: number, at: number, how: Drag['how']) => ({
    onPointerDown: start(key, how),
    onPointerMove: on,
    onPointerUp: drop,
    onPointerCancel: () => setDrag(null),
    onKeyDown: keys(at, how),
  })
  const change = (key: number, to: Partial<EditBox>) => onChange(boxes.map((b) => (b.key === key ? { ...b, ...to } : b)))
  const goal = drag?.how === 'move' ? drag.then.find((b) => b.key === drag.key) : undefined

  return (
    <>
      <p aria-live="polite" className="sr-only">
        {said}
      </p>
      <div ref={grid} className={cx(GRID, drag && 'select-none')}>
        {boxes.map((b, at) => {
          const held = drag?.key === b.key && drag.how === 'move'
          const now = held ? b : (drag?.then.find((t) => t.key === b.key) ?? b)
          const title = titleOf(b)
          return (
            <section
              key={b.key}
              data-box={b.key}
              aria-label={title}
              style={{ ...placeOf(now), ...(held && { transform: `translate(${drag.by.x}px, ${drag.by.y}px)` }) }}
              className={cx(TILE, PLACE, 'ring-1 ring-line', held && 'z-20 shadow-2xl ring-2 ring-brand', drag?.key === b.key && drag.how === 'size' && 'ring-2 ring-brand')}
            >
              <Frame
                title={title}
                still={b.show !== 'extras' || b.style !== 'note'}
                handle={
                  <button type="button" aria-label={`Move ${title}`} title="Drag to move, or use the arrow keys" className={cx('-ml-2 flex h-7 w-6 shrink-0 touch-none items-center justify-center rounded text-muted hover:bg-raised hover:text-fg', held ? 'cursor-grabbing' : 'cursor-grab')} {...handlers(b.key, at, 'move')}>
                    <svg aria-hidden viewBox="0 0 10 16" className="h-4 w-2.5" fill="currentColor">
                      {[2, 8, 14].map((y) => (
                        <g key={y}>
                          <circle cx="2" cy={y} r="1.4" />
                          <circle cx="8" cy={y} r="1.4" />
                        </g>
                      ))}
                    </svg>
                  </button>
                }
                actions={
                  <>
                    <StylePicker box={b} title={title} onChange={(to) => change(b.key, to)} />
                    <button type="button" aria-label={`Remove ${title}`} title="Remove" onClick={() => onChange(boxes.filter((o) => o.key !== b.key))} className="h-7 w-7 rounded text-muted hover:bg-raised hover:text-fg">
                      <span aria-hidden>✕</span>
                    </button>
                  </>
                }
              >
                {b.show === 'extras' && b.style === 'note' ? (
                  <textarea aria-label="Note" value={b.text ?? ''} maxLength={2000} placeholder="Write something" onChange={(e) => change(b.key, { text: e.target.value })} className="h-full min-h-20 w-full resize-none rounded-md border border-line bg-bg px-3 py-2 text-sm placeholder:text-muted" />
                ) : (
                  <Contents box={b} {...rest} />
                )}
              </Frame>
              <button type="button" aria-label={`Resize ${title}`} title="Drag to resize, or use the arrow keys" className="absolute bottom-0 right-0 hidden h-7 w-7 cursor-nwse-resize touch-none items-end justify-end rounded-br-lg p-1.5 text-muted hover:text-fg lg:flex" {...handlers(b.key, at, 'size')}>
                <span aria-hidden className="h-3 w-3 border-b-2 border-r-2 border-current" />
              </button>
            </section>
          )
        })}
        {goal && <div aria-hidden style={placeOf(goal)} className={cx('z-10 rounded-lg border-2 border-dashed border-brand/70 bg-brand/10', PLACE)} />}
      </div>
    </>
  )
}

const PICK = 'h-7 max-w-36 [field-sizing:content] cursor-pointer truncate rounded bg-raised px-1.5 text-[13px]'

/** How a box shows its topic, or which graph. */
function StylePicker({ box, title, onChange }: { box: EditBox; title: string; onChange: (to: Partial<EditBox>) => void }) {
  const styles = topicOf(box)?.styles ?? []
  if (box.show === 'graph') return <GraphPicker box={box} onChange={onChange} />
  // A clock is no note.
  if (box.show === 'extras' || styles.length < 2) return null
  return (
    <select aria-label={`How ${title} looks`} value={box.style} onChange={(e) => onChange({ style: e.target.value })} className={PICK}>
      {styles.map((s) => (
        <option key={s.key} value={s.key}>
          {s.name}
        </option>
      ))}
    </select>
  )
}

function GraphPicker({ box, onChange }: { box: EditBox; onChange: (to: Partial<EditBox>) => void }) {
  const saved = useSavedGraphs().data ?? []
  return (
    <select aria-label="Which graph" value={box.graph ?? ''} onChange={(e) => onChange({ graph: Number(e.target.value) })} className={PICK}>
      {!saved.some((g) => g.id === box.graph) && <option value={box.graph ?? ''}>Not there</option>}
      {saved.map((g) => (
        <option key={g.id} value={g.id}>
          {g.name}
        </option>
      ))}
    </select>
  )
}
