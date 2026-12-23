import { cx } from '../ui'
import { HEIGHT, LIVE, QUIET, SIGNALS, WIDTH, toPath } from './circuit'
import './circuit.css'

const DRAWING = { viewBox: `0 0 ${WIDTH} ${HEIGHT}`, preserveAspectRatio: 'xMidYMid slice', className: 'circuit-drawing' }

/**
 * Behind the pages without the sidebar: faint circuit lines that carry
 * signals to the card, and the name as a ghost. Decoration only; it stands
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
        {SIGNALS.map(({ trace, delay, ember }) => (
          <g key={delay} className={ember ? 'text-warn' : 'text-brand'}>
            <path className="circuit-tail" pathLength={1000} d={toPath(trace.points)} style={{ animationDelay: `${delay}s` }} />
            <path className="circuit-head" pathLength={1000} d={toPath(trace.points)} style={{ animationDelay: `${delay}s` }} />
          </g>
        ))}
      </svg>
    </div>
  )
}
