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
 * the orbs that CircuitBackground sends to the card. It stands still for
 * people who ask for less motion. The pictures come from scripts/watching-eye.mjs.
 */
export function WatchingEye() {
  return (
    <div role="img" aria-label="Sentinel" data-testid="watching-eye" className="watching-eye">
      <img src="/eye-tower.webp" alt="" />
      <div className="watching-eye-fire">
        <img src="/eye-fire.webp" alt="" />
      </div>
      {EMBERS.map(({ left, seconds, delay }) => (
        <span
          key={left}
          className="watching-eye-ember"
          style={{ left: `${left}%`, animationDuration: `${seconds}s`, animationDelay: `${delay}s` }}
        />
      ))}
      <img src="/eye-iris.webp" alt="" className="watching-eye-iris" />
    </div>
  )
}
