import type { CSSProperties } from 'react'
import { cx } from '../ui'
import { HEIGHT, LIVE, QUIET, SIGNALS, WIDTH, toPath } from './circuit'
import './circuit.css'

const DRAWING = { viewBox: `0 0 ${WIDTH} ${HEIGHT}`, preserveAspectRatio: 'xMidYMid slice', className: 'circuit-drawing' }

/** Stretches laid over each other, all ending at the orb: together they fade out behind it. */
const TRAIL = [180, 145, 112, 82, 56, 34, 16]

/**
 * Behind the pages without the sidebar: faint circuit lines that carry
 * shimmering orbs to the card, and the name as a ghost. Decoration only; it stands
 * still for people who ask for less motion.
 */
export function CircuitBackground() {
  return (
    <div aria-hidden="true" data-testid="circuit" className="pointer-events-none fixed inset-0 -z-10 select-none overflow-hidden">
      <div className="circuit-ghost">Sentinel</div>
      <svg {...DRAWING} fill="none">
        <g className="circuit-lines">
          {[...LIVE, ...QUIET].map(({ points, pads }) => (
            <g key={toPath(points)}>
              <path d={toPath(points)} />
              {pads.map(([x, y]) => (
                <circle key={`${x} ${y}`} cx={x} cy={y} r={4} />
              ))}
            </g>
          ))}
        </g>
      </svg>
      {/* A layer of its own, so moving signals never repaint the lines. */}
      <svg {...DRAWING} className={cx(DRAWING.className, 'circuit-signals')} fill="none">
        {SIGNALS.map(({ trace, delay }, i) => {
          const animationDelay = `${delay}s`
          return (
            // Starting far apart in the palette, so orbs on screen together differ.
            <g key={delay} className="circuit-colors" style={{ animationDelay: `${i * -5}s` }}>
              {/* Inside the group, because a gradient takes currentColor from where it is defined. */}
              <radialGradient id={`orb-${i}`}>
                <stop offset="0" stopColor="white" />
                <stop offset="0.14" stopColor="white" />
                <stop offset="0.26" stopColor="currentColor" stopOpacity="0.95" />
                <stop offset="0.45" stopColor="currentColor" stopOpacity="0.35" />
                <stop offset="1" stopColor="currentColor" stopOpacity="0" />
              </radialGradient>
              {TRAIL.map((length) => (
                <path
                  key={length}
                  className="circuit-trail"
                  pathLength={1000}
                  d={toPath(trace.points)}
                  style={{ animationDelay, '--length': `${length}px` } as CSSProperties}
                />
              ))}
              <g className="circuit-orb" style={{ animationDelay, offsetPath: `path("${toPath(trace.points)}")` }}>
                <circle className="circuit-shimmer" r={15} fill={`url(#orb-${i})`} />
                <path className="circuit-glint" d="M0-11L1.1-1.1L11 0L1.1 1.1L0 11L-1.1 1.1L-11 0L-1.1-1.1Z" />
              </g>
            </g>
          )
        })}
      </svg>
    </div>
  )
}
