import { useLayoutEffect, useRef } from 'react'
import { wakeEye } from './eye-moods'
import { useSignInOptions } from './use-sign-in-options'
import './watching-eye.css'

/** Sparks that rise off the fire: where from (% of the width), how long one takes and when, in seconds. */
const EMBERS = [
  { left: 36, seconds: 3.1, delay: 0 },
  { left: 61, seconds: 3.7, delay: -1.3 },
  { left: 46, seconds: 4.3, delay: -2.9 },
  { left: 69, seconds: 4.9, delay: -0.6 },
  { left: 29, seconds: 5.3, delay: -3.8 },
]

/**
 * The logo above the sign-in card, alive: the fire burns and the eye follows
 * the orbs that CircuitBackground sends to the card, blinks, and reacts to what
 * people do (eye-moods.ts). It stands still when its setting is off, and for
 * people who ask for less motion. The pictures come from scripts/watching-eye.mjs.
 */
export function WatchingEye() {
  const eye = useRef<HTMLDivElement>(null)
  const alive = useSignInOptions()?.eye ?? false
  // Layout effect: on the way out it still sees where the eye was.
  useLayoutEffect(() => (alive && eye.current ? wakeEye(eye.current) : undefined), [alive])
  return (
    <div ref={eye} data-alive={alive || undefined} role="img" aria-label="Sentinel" data-testid="watching-eye" className="watching-eye">
      <img src="/eye-tower.webp" alt="" />
      {/* Yellow and orange turn red; dark red stays. */}
      <svg width="0" height="0" className="absolute">
        <filter id="watching-eye-red" x="0" y="0" width="1" height="1" colorInterpolationFilters="sRGB">
          <feComponentTransfer>
            <feFuncG type="gamma" amplitude="0.5" exponent="3" />
            <feFuncB type="gamma" amplitude="0.3" exponent="3" />
          </feComponentTransfer>
        </filter>
      </svg>
      <div data-part="fire" className="watching-eye-fire">
        <img src="/eye-fire.webp" alt="" />
        <img src="/eye-fire.webp" alt="" className="watching-eye-red" />
      </div>
      {EMBERS.map(({ left, seconds, delay }) => (
        <span
          key={left}
          className="watching-eye-ember"
          style={{ left: `${left}%`, animationDuration: `${seconds}s`, animationDelay: `${delay}s` }}
        />
      ))}
      <div data-part="gaze" className="watching-eye-gaze">
        <img data-part="lid" src="/eye-iris.webp" alt="" className="watching-eye-lid" />
      </div>
    </div>
  )
}
