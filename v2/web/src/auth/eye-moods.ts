import { ApiError } from '../api/client'

/**
 * What the eye above the sign-in card is doing. Moods that pass by themselves
 * have a length below; the others last until something else happens.
 */
type Mood = 'idle' | 'read' | 'shut' | 'peek' | 'asleep' | keyof typeof PASSING

/** In milliseconds. The animations in watching-eye.css are as long. */
const PASSING = { wrong: 1600, roll: 1600, poke: 500, angry: 1200, startled: 900, in: 10_000 }

const READING = 2_500
const TIRED = 60_000

const NEWS = 'sentinel-eye'

/** Tells the eye, if one is on the page, that a sign-in worked, or why not. A server that is down is nobody's mistake. */
export function tellEye(news: 'in' | Error) {
  const refused = news instanceof ApiError && news.status >= 400 && news.status < 500
  if (news === 'in' || refused) window.dispatchEvent(new CustomEvent(NEWS, { detail: news === 'in' ? 'in' : 'refused' }))
}

const still = () => window.matchMedia('(prefers-reduced-motion: reduce)').matches

/** The text field that `target` is, or that it shows and hides. */
function fieldOf(target: EventTarget | null) {
  if (target instanceof HTMLInputElement) return target
  const before = target instanceof Element ? target.closest('button')?.previousElementSibling : null
  return before instanceof HTMLInputElement ? before : null
}

/**
 * Lets the eye react to what happens on the page. It only looks at which field
 * is used and how long its text is, never at what a password says, and a
 * refused sign-in looks the same whatever the reason. Nothing waits for it.
 */
export function wakeEye(eye: HTMLElement): () => void {
  const stop = new AbortController()
  const on = { signal: stop.signal, passive: true }
  let base: Mood = 'idle'
  let refusals = 0
  let pokes = 0
  let passing = 0
  let reading = 0
  let tired = 0

  function show(mood: Mood) {
    window.clearTimeout(passing)
    if (still()) return
    if (mood !== eye.dataset.mood) {
      // Glides from wherever each part is now, also out of a running animation.
      const parts = [...eye.querySelectorAll('[data-part]')]
      const from = parts.map((part) => getComputedStyle(part).transform)
      eye.dataset.mood = mood
      parts.forEach((part, i) => part.animate([{ transform: from[i] }, {}], { duration: 160, easing: 'ease-out' }))
    }
    if (mood in PASSING) passing = window.setTimeout(() => show(base), PASSING[mood as keyof typeof PASSING])
  }

  function rest(mood: Mood) {
    window.clearTimeout(reading)
    base = mood
    // A glare or a flare is not cut short, except to look away from a password.
    if (mood === 'shut' || !((eye.dataset.mood ?? 'idle') in PASSING)) show(mood)
  }

  function look(target: EventTarget | null, typed: boolean) {
    if (eye.dataset.mood === 'in') return
    const field = fieldOf(target)
    // The attribute, because Firefox leaves the property empty for passwords.
    if (field?.getAttribute('autocomplete')?.endsWith('-password')) rest(field.type === 'password' ? 'shut' : 'peek')
    else if (field && typed) {
      eye.style.setProperty('--along', String(Math.min(field.value.length / 24, 1)))
      rest('read')
      reading = window.setTimeout(() => rest('idle'), READING)
    } else if (base !== 'read') rest('idle')
  }

  // After React has shown or hidden the password, hence the wait.
  const later = (target: EventTarget | null, typed: boolean) => window.setTimeout(() => !stop.signal.aborted && look(target, typed))
  // It may wake after somebody began to type.
  const active = document.activeElement
  later(active, active instanceof HTMLInputElement && active.value !== '')
  document.addEventListener('focusin', (e) => later(e.target, false), on)
  document.addEventListener('focusout', (e) => e.relatedTarget === null && later(null, false), on)
  document.addEventListener('input', (e) => later(e.target, true), on)
  document.addEventListener(
    'click',
    (e) => {
      if (eye.contains(e.target as Node)) show(++pokes % 5 === 0 ? 'angry' : 'poke')
      // Enter in a field also clicks the form's button; the field is still the one in use.
      else later(fieldOf(e.target) ? e.target : document.activeElement, false)
    },
    on,
  )

  function awake() {
    window.clearTimeout(tired)
    tired = window.setTimeout(() => base === 'idle' && rest('asleep'), TIRED)
    if (base !== 'asleep') return
    base = 'idle'
    show('startled')
  }
  for (const sign of ['pointermove', 'pointerdown', 'keydown']) document.addEventListener(sign, awake, on)
  awake()

  window.addEventListener(
    NEWS,
    (e) => show((e as CustomEvent).detail === 'in' ? 'in' : ++refusals % 3 === 0 ? 'roll' : 'wrong'),
    on,
  )

  return () => {
    stop.abort()
    for (const timer of [passing, reading, tired]) window.clearTimeout(timer)
    if (eye.dataset.mood === 'in' && !still()) rushPast(eye)
  }
}

/** Signed in: a copy of the eye grows and fades over the page that is already there. */
function rushPast(eye: HTMLElement) {
  const { left, top } = eye.getBoundingClientRect()
  const copy = eye.cloneNode(true) as HTMLElement
  for (const name of ['role', 'aria-label', 'data-testid']) copy.removeAttribute(name)
  copy.setAttribute('aria-hidden', 'true')
  Object.assign(copy.style, { position: 'fixed', left: `${left}px`, top: `${top}px`, zIndex: '100', pointerEvents: 'none' })
  document.body.append(copy)
  const rush = copy.animate([{ opacity: 1 }, { transform: 'scale(3.2)', opacity: 0 }], { duration: 800, easing: 'ease-in', fill: 'forwards' })
  rush.onfinish = rush.oncancel = () => copy.remove()
}
