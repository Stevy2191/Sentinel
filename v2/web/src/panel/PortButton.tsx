import { useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from 'react'
import { createPortal } from 'react-dom'
import { loadOf, portState, type Port } from '../devices/ports'
import { bits } from '../status/graph'
import { stateText } from './lights'

export interface PortButtonProps {
  port: Port
  className?: string
  style?: CSSProperties
  onOpen: (port: Port) => void
  children?: ReactNode
}

/** A port on a front panel: point at it for its numbers, click for its page. */
export function PortButton({ port, className, style, onOpen, children }: PortButtonProps) {
  const ref = useRef<HTMLButtonElement>(null)
  const [shown, setShown] = useState(false)
  return (
    <>
      <button
        ref={ref}
        type="button"
        className={className}
        style={style}
        aria-label={`${port.name}: ${stateText(port)}${port.description ? `, ${port.description}` : ''}`}
        onClick={() => onOpen(port)}
        onMouseEnter={() => setShown(true)}
        onMouseLeave={() => setShown(false)}
        // A click also focuses it; that is not a reason to keep the box open.
        onFocus={(e) => setShown(e.currentTarget.matches(':focus-visible'))}
        onBlur={() => setShown(false)}
        onKeyDown={(e) => e.key === 'Escape' && setShown(false)}
      >
        {children}
      </button>
      {shown && <PortTip port={port} at={ref} />}
    </>
  )
}

function PortTip({ port, at }: { port: Port; at: RefObject<HTMLButtonElement | null> }) {
  const ref = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => {
    const place = () => {
      const [a, box] = [at.current?.getBoundingClientRect(), ref.current]
      if (!a || !box) return
      const above = a.top - box.offsetHeight - 8
      box.style.top = `${above < 8 ? a.bottom + 8 : above}px`
      box.style.left = `${Math.max(8, Math.min(a.left + a.width / 2 - box.offsetWidth / 2, window.innerWidth - box.offsetWidth - 8))}px`
    }
    place()
    window.addEventListener('scroll', place, true)
    window.addEventListener('resize', place)
    return () => {
      window.removeEventListener('scroll', place, true)
      window.removeEventListener('resize', place)
    }
  })
  const load = loadOf(port)
  const rows: Array<[string, string | null]> = [
    ['Speed', portState(port) === 'up' && port.speed_bps ? bits(port.speed_bps) : null],
    ['In', port.values['port.in'] === undefined ? null : bits(port.values['port.in'])],
    ['Out', port.values['port.out'] === undefined ? null : bits(port.values['port.out'])],
    ['Load', load === null ? null : load > 0 && load < 1 ? '<1%' : `${Math.round(load)}%`],
  ]
  return createPortal(
    <div ref={ref} role="tooltip" className="pointer-events-none fixed left-0 top-0 z-50 w-56 rounded-lg border border-line bg-raised px-3 py-2 text-xs text-fg shadow-xl">
      <p className="font-semibold">
        {port.name} <span className="font-normal text-muted">· {stateText(port)}</span>
      </p>
      {port.description && <p className="break-words text-muted">{port.description}</p>}
      <dl className="mt-1 grid grid-cols-[1fr_auto] gap-x-4 tabular-nums">
        {rows
          .filter(([, v]) => v !== null)
          .map(([k, v]) => (
            <div key={k} className="contents">
              <dt className="text-muted">{k}</dt>
              <dd className="text-right">{v}</dd>
            </div>
          ))}
      </dl>
    </div>,
    document.body,
  )
}
