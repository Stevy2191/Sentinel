import { useEffect, useId, useRef, useState, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { MiniGraph } from './MiniGraph'
import type { GraphData } from './types'

const WIDTH = 288
const DELAY = 300

interface HoverGraphProps {
  /** The check whose last 24 hours to show. */
  of: { host: number } | { service: number }
  /** What it is on; the graph shows on hover and keyboard focus. */
  children: ReactNode
}

/** Shows a check's last 24 hours beside whatever the pointer rests on. */
export function HoverGraph({ of, children }: HoverGraphProps) {
  const anchor = useRef<HTMLSpanElement>(null)
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined)
  const [box, setBox] = useState<DOMRect | null>(null)
  const id = useId()

  const open = (delay: number) => {
    clearTimeout(timer.current)
    timer.current = setTimeout(() => setBox(anchor.current?.getBoundingClientRect() ?? null), delay)
  }
  const close = () => {
    clearTimeout(timer.current)
    setBox(null)
  }
  useEffect(() => () => clearTimeout(timer.current), [])
  useEffect(() => {
    if (!box) return
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && close()
    window.addEventListener('scroll', close, true)
    window.addEventListener('keydown', onKey)
    return () => {
      window.removeEventListener('scroll', close, true)
      window.removeEventListener('keydown', onKey)
    }
  }, [box])

  return (
    <span
      ref={anchor}
      aria-describedby={box ? id : undefined}
      onPointerEnter={(e) => e.pointerType === 'mouse' && open(DELAY)}
      onPointerLeave={(e) => e.pointerType === 'mouse' && close()}
      onFocus={() => open(DELAY)}
      onBlur={close}
      onClick={() => open(0)}
    >
      {children}
      {box && createPortal(<Card id={id} of={of} box={box} />, document.body)}
    </span>
  )
}

function Card({ id, of, box }: { id: string; of: HoverGraphProps['of']; box: DOMRect }) {
  const path = 'host' in of ? `/status/hosts/${of.host}/graph` : `/status/services/${of.service}/graph`
  const graph = useQuery({ queryKey: ['graph', path], queryFn: ({ signal }) => api<GraphData>('GET', path, undefined, signal), staleTime: 60_000 })
  const drawn = graph.data?.series.filter((s) => s.points.length > 0) ?? []
  const below = box.bottom < window.innerHeight * 0.6
  return (
    <div
      id={id}
      role="tooltip"
      style={{
        width: WIDTH,
        left: Math.max(8, Math.min(box.left, window.innerWidth - WIDTH - 8)),
        ...(below ? { top: box.bottom } : { bottom: window.innerHeight - box.top }),
      }}
      className="fixed z-40 py-1.5"
    >
      <div className="space-y-3 rounded-lg border border-line bg-surface p-4 text-sm shadow-2xl">
        <p className="text-xs font-semibold">Last 24 hours</p>
        {graph.isPending ? (
          <div className="h-16 animate-pulse rounded bg-raised" />
        ) : graph.isError ? (
          <p className="text-muted">The graph could not be loaded: {graph.error.message}</p>
        ) : drawn.length === 0 ? (
          <p className="text-muted">Nothing measured yet.</p>
        ) : (
          drawn.map((s) => <MiniGraph key={s.metric + s.instance} series={s} from={graph.data.from} to={graph.data.to} />)
        )}
      </div>
    </div>
  )
}
