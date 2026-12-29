// The home page: the landscape you can break, the screenshots, the Copy
// button and the search.
import './home.css'
import hostDetail from '../../docs/screenshots/host-detail.png'
import networkMap from '../../docs/screenshots/network-map.png'
import overview from '../../docs/screenshots/overview.png'
import problem from '../../docs/screenshots/problem.png'
import server from '../../docs/screenshots/server.png'
import { edge, farRidge, landscape, type Landscape } from './landscape'
import { el, startSearch } from './search'
import { TOWN, behind, outage, toggle } from './town'

const hero = el('top')
const scene = el<SVGSVGElement>('scene')
let drawn: Landscape | undefined
let cut = new Set<string>()
let last = ''
let touched = false

function draw() {
  const phone = matchMedia('(max-width: 900px)').matches
  const [width, height] = [hero.clientWidth, hero.clientHeight]
  drawn = landscape({ width, height, phone, towerTop: el('room').offsetTop, below: phone ? el('note').offsetHeight + 22 : 0 })
  scene.setAttribute('viewBox', `0 0 ${width} ${height}`)
  scene.innerHTML = drawn.svg
  const eye = el('eye').style
  eye.left = `${drawn.eye.x}px`
  eye.top = `${drawn.eye.y}px`
  eye.setProperty('--u', `${drawn.eye.scale * 1.12}px`)
  show()
}

/** Turns the iris toward a point of the page's top. */
function look(x: number, y: number) {
  if (!drawn) return
  const [dx, dy] = [x - drawn.eye.x, y - drawn.eye.y]
  const far = Math.hypot(dx, dy) || 1
  const turn = Math.min(1, far / 260) * drawn.eye.scale
  el('iris').style.transform = `translate(${(dx / far) * turn * 30}px, ${(dy / far) * turn * 15}px)`
}

function show() {
  if (!drawn) return
  const { down, unreachable } = outage(cut)
  for (const b of scene.querySelectorAll<SVGElement>('.b')) {
    const name = b.dataset.name ?? ''
    const isDown = down.includes(name)
    const dark = isDown || unreachable.includes(name)
    b.classList.toggle('off', dark)
    b.classList.toggle('cut', isDown)
    b.setAttribute('aria-label', `${name}, ${isDown ? 'down. Bring it back' : dark ? 'cannot be reached' : 'up. Take it down'}`)
  }
  for (const c of scene.querySelectorAll<SVGElement>('[data-to]')) {
    const name = c.dataset.to ?? ''
    c.classList.toggle('off', down.includes(name) || unreachable.includes(name))
  }

  const name = down.includes(last) ? last : down.at(-1)
  const beam = el('beam')
  el('note').classList.toggle('bad', Boolean(name))
  el('fix').hidden = !name
  beam.classList.toggle('on', Boolean(name))
  if (!name) {
    el('note-title').textContent = `All ${TOWN.length} are up`
    el('note-text').textContent = `${matchMedia('(hover: none)').matches ? 'Tap' : 'Click'} any building to take it down, and see what Sentinel would send.`
    el('note-sum').textContent = ''
    return
  }
  const others = behind(name)
  el('note-title').textContent = `${name} is down`
  el('note-text').textContent = `No replies from ${TOWN.find((b) => b.name === name)?.address}. ${others.length ? `Behind it, and out of reach: ${others.join(', ')}.` : 'Nothing else is behind it.'}`
  el('note-sum').textContent = `Sent: ${down.length} message${down.length > 1 ? 's' : ''}. Held back: ${unreachable.length}.`
  const at = drawn.spots.get(name)
  if (!at) return
  const { x, y } = drawn.eye
  beam.setAttribute('d', `M${x - 7} ${y + 8}L${at.x - 58} ${at.y + 4}H${at.x + 58}L${x + 7} ${y + 8}Z`)
  look(at.x, at.y - 30)
}

function choose(target: EventTarget | null) {
  const name = target instanceof Element ? target.closest<SVGElement>('.b')?.dataset.name : undefined
  if (!name) return false
  touched = true
  last = name
  cut = toggle(cut, name)
  show()
  return true
}
scene.addEventListener('click', (e) => choose(e.target))
scene.addEventListener('keydown', (e) => {
  if ((e.key === 'Enter' || e.key === ' ') && choose(e.target)) e.preventDefault()
})
el('fix').addEventListener('click', () => {
  touched = true
  cut = new Set()
  show()
})
hero.addEventListener('pointermove', (e) => {
  if (cut.size > 0 || e.pointerType !== 'mouse') return
  const box = hero.getBoundingClientRect()
  look(e.clientX - box.left, e.clientY - box.top)
})
// Also runs once at the start, and when the font has changed the height.
new ResizeObserver(draw).observe(hero)
setTimeout(() => {
  if (touched) return
  last = 'annex-dist-01'
  cut = new Set([last])
  show()
}, 1500)

function edges() {
  document.querySelectorAll<SVGSVGElement>('.edge').forEach((e, i) => {
    e.innerHTML = edge(e.clientWidth, i * 77 + 5, 'currentColor')
  })
  const far = el('far')
  far.innerHTML = farRidge(far.clientWidth, far.clientHeight)
}
new ResizeObserver(edges).observe(document.querySelector('footer') ?? document.body)

const SHOTS = [
  { src: overview, caption: 'What needs someone right now, in one line at the top.', alt: 'The Overview page: 13 of 17 hosts up, and the active problems, the worst first' },
  { src: networkMap, caption: 'It draws itself from the links between your devices. Here the link to the annex is broken.', alt: 'The network map: internet, firewall, core switches and the annex behind a broken link' },
  { src: hostDetail, caption: 'The front of the switch, with every port as it is now, above a day of graphs.', alt: 'A switch with its numbers, front panel and graphs' },
  { src: server, caption: 'CPU, memory, the fullest disk and the network, from the agent on the server.', alt: 'A server with CPU, memory, disk and network numbers and graphs' },
  { src: problem, caption: 'What happened, when, and the tools to look into it, on one page.', alt: 'A switch that is down: what happened, quick actions and a graph with the start marked' },
]
const tabs = [...document.querySelectorAll<HTMLButtonElement>('#tabs button')]
function open(i: number) {
  const shot = SHOTS[i]
  if (!shot) return
  tabs.forEach((t, j) => {
    t.setAttribute('aria-selected', String(i === j))
    t.tabIndex = i === j ? 0 : -1
  })
  const picture = el<HTMLImageElement>('picture')
  picture.src = shot.src
  picture.alt = shot.alt
  el('caption').textContent = shot.caption
}
tabs.forEach((tab, i) => {
  tab.addEventListener('click', () => open(i))
  tab.addEventListener('keydown', (e) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key]
    if (!step) return
    e.preventDefault()
    const next = (i + step + tabs.length) % tabs.length
    open(next)
    tabs[next]?.focus()
  })
})

el('copy').addEventListener('click', async () => {
  let said = 'Copied'
  try {
    await navigator.clipboard.writeText(el('command').textContent ?? '')
  } catch {
    getSelection()?.selectAllChildren(el('command'))
    said = 'Selected, now copy'
  }
  el('copy').textContent = said
  setTimeout(() => (el('copy').textContent = 'Copy'), 2000)
})

startSearch()
