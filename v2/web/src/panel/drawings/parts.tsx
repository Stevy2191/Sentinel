import type { CSSProperties, ReactNode } from 'react'
import type { Port } from '../../devices/ports'
import { PortButton } from '../PortButton'
import type { Blink, Light } from '../lights'
import { lightClass } from './light-class'

/** A port of a drawing, if the device has it. */
export interface Hit {
  port?: Port
  onOpen: (port: Port) => void
  /** Rings go out from it, so that it is found among 48. */
  alert: boolean
}

interface PortHitProps {
  hit: Hit
  className: string
  style?: CSSProperties
  children?: ReactNode
  /** Not for a light away from the port. */
  wave?: boolean
}

function PortHit({ hit, className, style, children, wave = true }: PortHitProps) {
  if (!hit.port) return <span className={className} style={style} aria-hidden />
  return (
    <PortButton port={hit.port} onOpen={hit.onOpen} className={className} style={style}>
      {children}
      {wave && hit.alert && (
        <span className="rf-wave rf-wave-yellow" aria-hidden>
          <i />
          <i />
        </span>
      )}
    </PortButton>
  )
}

export interface Led {
  side: 'left' | 'right'
  light: Light
  flicker: Blink
}

/** An RJ45 jack: metal body, dark opening with its latch notch and pins
 *  (mirrored on the bottom row), and its LEDs. */
export function Rj45Jack({ x, y, flip, leds, hit }: { x: number; y: number; flip?: boolean; leds: Led[]; hit: Hit }) {
  return (
    <PortHit hit={hit} className={`rf-jack${flip ? ' rf-flip' : ''}`} style={{ left: x, top: y }}>
      <i className="rf-hole" />
      <i className="rf-pins" />
      {leds.map((l) => (
        <i key={l.side} className={`rf-led rf-${l.side} ${lightClass(l.light, l.flicker)}`} />
      ))}
    </PortHit>
  )
}

export interface CagePort {
  hit: Hit
  light: Light
  flicker: Blink
}

/** An SFP+ housing: two empty cages, connector edges facing the bar, and the
 *  bar between them: arrows carrying each cage's state (▲ top, ▼ bottom), or
 *  a plain metal divider. */
export function SfpHousing({ x, y, top, bottom, bar }: { x: number; y: number; top: CagePort; bottom: CagePort; bar: 'arrows' | 'plain' }) {
  return (
    <div className="rf-sfpbox" style={{ left: x, top: y }}>
      <PortHit hit={top.hit} className="rf-cage" style={{ top: 1 }}>
        <i className="rf-edge" style={{ top: 12 }} />
        <i className="rf-clip" />
      </PortHit>
      {bar === 'arrows' ? (
        <div className="rf-bar">
          <span className={`rf-a ${lightClass(top.light, top.flicker)}`}>▲</span>
          <span className={`rf-b ${lightClass(bottom.light, bottom.flicker)}`}>▼</span>
        </div>
      ) : (
        <div className="rf-bar rf-plain" />
      )}
      <PortHit hit={bottom.hit} className="rf-cage" style={{ top: 35 }}>
        <i className="rf-edge" style={{ top: 4 }} />
        <i className="rf-clip" />
      </PortHit>
    </div>
  )
}

/** A status panel light with its number under it (ES-16-XG). */
export function PanelLight({ number, light, flicker, hit }: { number: number; light: Light; flicker: Blink; hit: Hit }) {
  return (
    <PortHit hit={hit} className="rf-lamp" wave={false}>
      <span className={`rf-dot ${lightClass(light, flicker)}`} />
      <span className="rf-pnum">{number}</span>
    </PortHit>
  )
}

const BOLT = <path d="M3.6 0 0.8 4h1.9L2.3 7 5.2 3H3.3z" fill="currentColor" />

/** A printed port label: its number, and the PoE bolt (+ / ++) or WAN globe
 *  printed beside it. */
export function PrintedLabel({
  x,
  y,
  n,
  poe,
  globe,
  w,
}: {
  x: number
  y: number
  n: number | string
  poe?: '' | '+' | '++'
  globe?: boolean
  /** Center the label over a part this wide that starts at x. */
  w?: number
}) {
  return (
    <div className="rf-lbl" style={{ left: x, top: y, ...(w ? { width: w, textAlign: 'center' } : {}) }}>
      {n}
      {poe !== undefined && <svg viewBox="0 0 6 7">{BOLT}</svg>}
      {poe ? <sup>{poe}</sup> : null}
      {globe && (
        <svg viewBox="0 0 8 8" className="rf-globe" style={{ width: 7, height: 7 }}>
          <circle cx="4" cy="4" r="3.4" fill="none" stroke="currentColor" strokeWidth=".9" />
          <path d="M.6 4h6.8M4 .6c-1.6 2-1.6 4.8 0 6.8M4 .6c1.6 2 1.6 4.8 0 6.8" stroke="currentColor" strokeWidth=".7" fill="none" />
        </svg>
      )}
    </div>
  )
}

export function SpeedTag({ x, y, w, text }: { x: number; y: number; w: number; text: string }) {
  return (
    <div className="rf-pill" style={{ left: x, top: y, width: w }}>
      {text}
    </div>
  )
}

export function Reset({ x, y }: { x: number; y: number }) {
  return (
    <>
      <div className="rf-reset" style={{ left: x, top: y }} />
      <div className="rf-resetl" style={{ left: x + 10, top: y + 0.5 }}>
        RESET
      </div>
    </>
  )
}

/** One line of a printed legend: a color chip (or the ▲▼ arrows in that
 *  color, for SFP legends) and its meaning. */
export interface LegendItem {
  label: string
  color: 'off' | 'orange' | 'green' | 'yellow' | 'pale' | 'white'
  arrows?: string
}

/** A printed LED legend (EdgeSwitch): an icon, its title and the colors
 *  the real LEDs use. They are printed on the case, so they never change. */
export function Legend({ x, y, title, items, row }: { x: number; y: number; title?: string; items: LegendItem[]; row?: boolean }) {
  return (
    <div className={row ? 'rf-lgd rf-lgd-row' : 'rf-lgd'} style={{ left: x, top: y }}>
      {title && <span className="rf-lgd-ic" />}
      {title && <b>{title}</b>}
      {items.map((it) => (
        <span key={it.label}>
          {it.arrows ? <span className={`rf-c-${it.color}`}>{it.arrows} </span> : <i className={`rf-k rf-c-${it.color}`} />}
          {it.label}
        </span>
      ))}
    </div>
  )
}
