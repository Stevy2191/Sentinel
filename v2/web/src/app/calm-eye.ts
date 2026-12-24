/** One picture of the fire per tick: 8 a second, so 30 of them burn for about 4 seconds. */
const TICK = 125
const PICTURES = 30

/** Where it looks, in % of the iris: mostly straight ahead. */
const LOOKS = ['none', 'none', 'none', 'translate(-24%, 0)', 'translate(24%, 0)', 'translate(-18%, 12%)', 'translate(16%, 13%)', 'translate(17%, -10%)']

const between = (from: number, to: number) => Math.round((from + Math.random() * (to - from)) / TICK)

/**
 * Lets the logo burn, glance around and blink. It is on screen all day, so a
 * slow timer moves it, not a CSS animation: that would have the browser draw
 * 60 times a second. Nothing moves in a hidden tab or for less motion.
 */
export function calmEye(logo: HTMLElement): () => void {
  const [fire, gaze, lid] = ['fire', 'gaze', 'lid'].map((part) => logo.querySelector<HTMLElement>(`[data-part='${part}']`))
  if (!fire || !gaze || !lid) return () => {}
  const less = window.matchMedia('(prefers-reduced-motion: reduce)')
  let picture = 0
  let look = between(2_000, 4_000)
  let blink = between(3_000, 6_000)
  const timer = window.setInterval(() => {
    if (document.hidden || less.matches) return
    picture = (picture + 1) % PICTURES
    fire.style.transform = `translateY(${(-100 * picture) / PICTURES}%)`
    if (--look <= 0) {
      gaze.style.transform = LOOKS[Math.floor(Math.random() * LOOKS.length)] ?? 'none'
      look = between(2_500, 7_000)
    }
    blink--
    if (blink === 0) lid.style.transform = 'scale(1.6, 0.15)'
    else if (blink < 0) {
      lid.style.transform = 'none'
      blink = between(4_000, 10_000)
    }
  }, TICK)
  return () => {
    window.clearInterval(timer)
    for (const part of [fire, gaze, lid]) part.style.transform = ''
  }
}
