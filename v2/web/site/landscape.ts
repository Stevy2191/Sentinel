// Draws the landscape of the home page as SVG text: sky, mountains, the
// tower, the pines and the town. Everything is in the page's own pixels, so
// it fits every window without stretching.
import { TOWN, type Building } from './town'

export interface Point {
  x: number
  y: number
}
/** x and half width in parts of the window or pixels; height in pixels. */
type Peak = [x: number, height: number, halfWidth: number]

const repeat = (n: number, draw: (i: number) => string) => Array.from({ length: n }, (_, i) => draw(i)).join('')

/** The same "random" numbers every time, from 0 to 1. */
export function dice(seed: number) {
  let q = seed
  return () => (q = (q * 16807) % 2147483647) / 2147483647
}

/** Mountains in two flat colors; the side that faces the light is `lit`. */
export function ridge(width: number, height: number, base: number, peaks: Peak[], dark: string, lit: string, lightX: number): string {
  let outline = `M0 ${height}V${base}`
  let light = ''
  for (const [at, h, w] of peaks) {
    const x = at * width
    const top = `${x} ${base - h}`
    const left = `${x - w * 0.45} ${base - h * 0.52}L${x - w * 0.3} ${base - h * 0.6}`
    const right = `${x + w * 0.22} ${base - h * 0.72}L${x + w * 0.5} ${base - h * 0.46}`
    outline += `L${x - w} ${base}L${left}L${top}L${right}L${x + w} ${base}`
    light +=
      x < lightX
        ? `M${top}L${right}L${x + w} ${base}H${x + w * 0.34}L${x + w * 0.2} ${base - h * 0.36}L${x + w * 0.06} ${base - h * 0.5}Z`
        : `M${top}L${x - w * 0.3} ${base - h * 0.6}L${x - w * 0.45} ${base - h * 0.52}L${x - w} ${base}H${x - w * 0.36}L${x - w * 0.22} ${base - h * 0.3}L${x - w * 0.06} ${base - h * 0.52}Z`
  }
  return `<path d="${outline}L${width} ${base}V${height}H0Z" fill="${dark}"/><path d="${light}" fill="${lit}"/>`
}

export const pine = (x: number, y: number, h: number, fill: string) =>
  `<path fill="${fill}" d="M${x} ${y - h}L${x + h * 0.2} ${y - h * 0.58}H${x + h * 0.1}L${x + h * 0.28} ${y - h * 0.26}H${x + h * 0.13}L${x + h * 0.34} ${y}H${x - h * 0.34}L${x - h * 0.13} ${y - h * 0.26}H${x - h * 0.28}L${x - h * 0.1} ${y - h * 0.58}H${x - h * 0.2}Z"/>`

const windows = (x: number, y: number, columns: number, rows: number, w = 7, h = 9, stepX = 13, stepY = 16) =>
  repeat(rows, (r) => repeat(columns, (c) => `<rect class="win" x="${x + c * stepX}" y="${y + r * stepY}" width="${w}" height="${h}"/>`))
const walls = (w: number, h: number) =>
  `<rect class="wall" x="${-w / 2}" y="${-h}" width="${w}" height="${h}"/><rect class="side" x="${w / 4}" y="${-h}" width="${w / 4}" height="${h}"/>`

/** Each building stands on 0,0. */
const DRAWINGS: Record<Building['drawing'], { height: number; art: string }> = {
  house: { height: 62, art: `${walls(56, 34)}<path class="roof" d="M-36-34 0-62 36-34Z"/>${windows(-20, -25, 3, 1, 9, 12, 16)}` },
  gate: {
    height: 78,
    art: `<path class="wall" d="M-40 0V-58H-18V-38H18V-58H40V0H14V-16A14 14 0 0 0-14-16V0Z"/><path class="side" d="M29 0V-58H40V0Z"/><path class="roof" d="M-45-58-29-78-13-58ZM13-58 29-78 45-58Z"/>${windows(-33, -48, 1, 1)}${windows(25, -48, 1, 1)}`,
  },
  office: { height: 112, art: `${walls(74, 104)}<path class="roof" d="M-42-104V-112H42V-104Z"/>${windows(-29, -94, 4, 5, 8, 10, 16.5, 18)}` },
  rack: { height: 80, art: `${walls(50, 72)}<path class="roof" d="M-29-72V-80H29V-72Z"/>${windows(-18, -62, 1, 5, 36, 4, 0, 12)}` },
  tallRack: { height: 94, art: `${walls(50, 86)}<path class="roof" d="M-29-86V-94H29V-86Z"/>${windows(-18, -76, 1, 6, 36, 4, 0, 12)}` },
  annex: { height: 78, art: `${walls(78, 56)}<path class="roof" d="M-43-56V-78L-15-56V-78L13-56V-78L43-56Z"/>${windows(-31, -44, 4, 2, 10, 10, 17, 17)}` },
  mast: {
    height: 106,
    art: '<path class="wall" fill-rule="evenodd" d="M-16 0-3-84H3L16 0H10L6-24H-6L-10 0ZM-5-32H5L3-60H-3Z"/><path class="waves" d="M-20-104A26 26 0 0 0-20-72M20-104A26 26 0 0 1 20-72M-12-98A16 16 0 0 0-12-78M12-98A16 16 0 0 1 12-78"/><circle class="win" cy="-88" r="6"/>',
  },
  shed: { height: 60, art: `${walls(66, 42)}<path class="roof" d="M-38-42V-50L38-60V-42Z"/>${windows(-24, -30, 2, 1, 18, 18, 28)}` },
}

const SKY: Array<[radius: number, fill: string]> = [
  [700, '#651b33'],
  [520, '#83222f'],
  [372, '#a82a2a'],
  [292, '#cf4026'],
  [222, '#ec6a29'],
  [158, '#fb9a35'],
  [98, '#ffc861'],
]

/** The tower. Its top is the logo's, in flat colors, in the logo's units. */
function tower(eye: Point, scale: number, foot: number): string {
  const y = (foot - eye.y) / scale + 200
  const shape = (points: Point2[], fill: string) => `<path fill="${fill}" d="M${points.map((p) => p.join(' ')).join('L')}Z"/>`
  let out =
    shape([[96, 470], [416, 470], [446, y], [66, y]], '#17323d') +
    shape([[256, 470], [416, 470], [446, y], [256, y]], '#0f2630') +
    shape([[116, 470], [146, 470], [132, y], [96, y]], '#2b4c58') +
    shape([[366, 470], [396, 470], [416, y], [380, y]], '#1b3b46')
  for (let w = 560; w < y - 50; w += 112) out += shape([[244, w + 34], [244, w + 10], [256, w], [268, w + 10], [268, w + 34]], '#ffc861')
  const half = (dark: string, stone: string, tooth: string) =>
    `<path d="M496 8C462 100 512 190 494 290L480 352L478 420H256V424C506 410 436 120 496 8Z" fill="${dark}"/>
     <path d="M496 8C404 96 456 352 256 366V424C506 410 436 120 496 8Z" fill="#f58a2e"/>
     <path d="M496 8C404 96 456 352 256 366V382C474 372 420 110 496 8Z" fill="#ffdf8c"/>
     <path d="M256 420H420L504 358V412L488 420L480 452L452 462L438 500H256Z" fill="${stone}"/>
     <path d="M457 408V382L483 374V408ZM419 430V404L445 396V430ZM381 436V410L407 402V436ZM343 440V414L369 406V440ZM305 442V416L331 408V442Z" fill="${tooth}"/>`
  out += half('#0f2630', '#17323d', '#2b4c58')
  out += `<g transform="matrix(-1 0 0 1 512 0)">${half('#2b4c58', '#2b4c58', '#46707b')}</g>`
  out += '<path d="M224 444V408L256 390L288 408V444Z" fill="#46707b"/>'
  return `<g transform="translate(${eye.x - 256 * scale} ${eye.y - 200 * scale}) scale(${scale})">${out}</g>`
}
type Point2 = [number, number]

export interface Frame {
  width: number
  height: number
  phone: boolean
  /** Where the room for the tower starts on a phone. */
  towerTop: number
  /** What the message takes at the bottom on a phone. */
  below: number
}

export interface Landscape {
  svg: string
  eye: Point & { scale: number }
  /** Where each building stands. */
  spots: Map<string, Point>
}

export function landscape({ width: W, height: H, phone, towerTop, below }: Frame): Landscape {
  const scale = phone ? Math.min(0.62, W / 750) : Math.min(0.86, Math.max(0.6, W / 1750))
  const upper = phone ? H - below - 222 : H - 86
  const lower = phone ? H - below - 62 : upper
  const base = upper - (phone ? 86 : 104)
  const eye = { x: W * (phone ? 0.5 : 0.745), y: phone ? towerTop + 200 * scale + 22 : Math.max(210 * scale + 72, H * 0.315), scale }
  const m = phone ? 0.5 : 1
  const hills = (peaks: Peak[]) => peaks.map(([x, h, w]): Peak => [x, h * m, w * m])

  let out = SKY.map(([r, fill]) => `<circle cx="${eye.x}" cy="${eye.y}" r="${r * (phone ? 0.55 : W / 1440)}" fill="${fill}"/>`).join('')
  out += ridge(W, H, base + 10, hills([[0.02, 190, 210], [0.2, 140, 190], [0.42, 205, 230], [0.63, 150, 170], [0.9, 215, 240], [1.04, 150, 150]]), '#6b3440', '#a5493c', eye.x)
  out += ridge(W, H, base + 26, hills([[0.09, 120, 190], [0.3, 150, 220], [0.53, 105, 190], [1, 150, 230]]), '#2c4650', '#56605c', eye.x)
  out += tower(eye, scale, base + 34)
  out += ridge(W, H, base + 46, hills([[-0.02, 96, 240], [0.4, 70, 300], [0.745, 64, 330], [1.03, 110, 220]]), '#164049', '#215660', eye.x)

  const random = dice(7)
  for (let x = -10; x < W + 20; x += phone ? 15 : 21) {
    if (Math.abs(x - eye.x) > 70 * scale || random() < 0.3) out += pine(x + random() * 8, base + 54 + random() * 8, (phone ? 26 : 40) + random() * (phone ? 16 : 30), '#0f3038')
  }
  out += `<path d="M0 ${base + 50}H${W}V${H}H0Z" fill="#10363e"/>`
  out += `<path d="M0 ${lower + 30}${repeat(25, (i) => `L${(W * i) / 24} ${lower + 30 + (i % 2 ? 5 : 0)}`)}V${H}H0Z" fill="#0a262d"/>`
  out += '<path id="beam"/>'

  const side = phone ? 0 : Math.max(70, (W - 1240) / 2 + 50)
  const spots = new Map<string, Point>()
  TOWN.forEach((b, i) => {
    const [row, column] = b.phone
    spots.set(b.name, phone ? { x: (W * (column + 0.5)) / 4, y: row ? lower : upper } : { x: side + ((W - 2 * side) * i) / (TOWN.length - 1), y: upper })
  })

  let buildings = ''
  const size = phone ? 0.92 : Math.min(1.15, W / 1300)
  TOWN.forEach((b, i) => {
    const at = spots.get(b.name) ?? { x: 0, y: 0 }
    const from = b.parent && spots.get(b.parent)
    if (from) {
      const d = cable(from, at, i, phone)
      out += `<path class="cable" data-to="${b.name}" d="${d}"/><path class="pulse" data-to="${b.name}" d="${d}"/>`
    }
    const { height, art } = DRAWINGS[b.drawing]
    const reach = phone ? 46 : 58
    buildings += `<g class="b" tabindex="0" role="button" data-name="${b.name}" transform="translate(${at.x} ${at.y})">
      <rect class="hit" x="${-reach}" y="${-height * size - 12}" width="${reach * 2}" height="${height * size + 38}" rx="8"/>
      <g transform="scale(${size})">${art}</g><text y="19">${b.name}</text>
      <g class="mark" transform="translate(${26 * size} ${-height * size})"><circle r="12"/><path class="x" d="M-4-4 4 4M4-4-4 4"/><path class="q" d="M-4.500-3Q-4-7 0-7T4.500-3Q4.500-.5 0 1V2.500M0 7V7.100"/></g></g>`
  })
  return { svg: out + buildings, eye, spots }
}

/** Goes under the ground from one building to the next. */
function cable(from: Point, to: Point, i: number, phone: boolean): string {
  // Cables that leave the same building do not lie on top of each other.
  const x = from.x + ((i % 3) - 1) * 5
  if (from.y !== to.y) return `M${x} ${from.y + 27}V${from.y + 36 + i * 3}H${to.x}V${to.y - 20}`
  const y = from.y + 40 + Math.min(30, Math.abs(to.x - from.x) * (phone ? 0.09 : 0.055))
  const turn = to.x > from.x ? 10 : -10
  return `M${x} ${from.y + 27}V${y - 10}Q${x} ${y} ${x + turn} ${y}H${to.x - turn}Q${to.x} ${y} ${to.x} ${y - 10}V${to.y + 27}`
}

/** The torn edge between two sections. */
export function edge(width: number, seed: number, fill: string): string {
  const random = dice(seed)
  const n = Math.max(6, Math.round(width / 95))
  const d = repeat(n, (i) => `L${((width * (i + 0.65)) / n).toFixed()} ${(6 + random() * 30).toFixed()}L${((width * (i + 1)) / n).toFixed()} ${(10 + random() * 28).toFixed()}`)
  return `<path fill="${fill}" d="M0 46V22${d}V46Z"/>`
}

/** The mountains above the footer. */
export function farRidge(W: number, H: number): string {
  const m = H / 210
  const hills = (peaks: Peak[]) => peaks.map(([x, h, w]): Peak => [x, h * m, w * m])
  let out =
    ridge(W, H, H - 40 * m, hills([[0.08, 110, 190], [0.33, 140, 230], [0.6, 95, 190], [0.86, 150, 240]]), '#e07b34', '#f0983f', W / 2) +
    ridge(W, H, H - 14 * m, hills([[0, 80, 200], [0.22, 95, 190], [0.5, 70, 210], [0.74, 90, 190], [1, 85, 210]]), '#8c2f30', '#b8452f', W / 2)
  const random = dice(3)
  for (let x = 0; x < W + 10; x += 22) out += pine(x + random() * 9, H + 2, 34 + random() * 34, '#0a262d')
  return out
}
