const STYLES = ['fill', 'fill-opacity', 'stroke', 'stroke-opacity', 'stroke-width', 'stroke-dasharray', 'font-size', 'font-weight', 'text-anchor', 'opacity'] as const

/** Hands a file to the browser. */
export function save(name: string, content: Blob) {
  const url = URL.createObjectURL(content)
  const a = document.createElement('a')
  a.href = url
  a.download = name
  a.click()
  setTimeout(() => URL.revokeObjectURL(url), 10_000)
}

/** "Core uplinks" -> "core-uplinks". */
export const fileName = (title: string) => title.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '').slice(0, 60) || 'graph'

const color = (el: Element, name: 'color' | 'background-color') => getComputedStyle(el).getPropertyValue(name)

export interface Entry {
  name: string
  /** An element that has its color. */
  of: Element
}

/** Draws the graphs of a page as one picture, twice as sharp as on screen,
 * with the title above and what the lines are below. */
export async function picture(charts: SVGSVGElement[], title: string, detail: string, entries: Entry[], page: Element): Promise<Blob> {
  const width = Math.max(...charts.map((c) => c.width.baseVal.value))
  const above = 56
  const row = 20
  const heights = charts.map((c) => c.height.baseVal.value)
  const height = above + heights.reduce((a, b) => a + b + 8, 0) + entries.length * row + 16
  const canvas = document.createElement('canvas')
  canvas.width = width * 2
  canvas.height = height * 2
  const to = canvas.getContext('2d')
  if (!to) throw new Error('This browser cannot draw it.')
  to.scale(2, 2)
  to.fillStyle = color(page, 'background-color')
  to.fillRect(0, 0, width, height)
  const font = getComputedStyle(page).fontFamily
  const ink = color(page, 'color')
  to.fillStyle = ink
  to.font = `600 16px ${font}`
  to.fillText(title, 12, 24, width - 24)
  to.font = `12px ${font}`
  to.fillText(detail, 12, 42, width - 24)
  let y = above
  for (const [i, chart] of charts.entries()) {
    const image = new Image()
    image.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(alone(chart, font))}`
    await image.decode()
    to.drawImage(image, 0, y)
    y += (heights[i] ?? 0) + 8
  }
  for (const e of entries) {
    to.fillStyle = color(e.of, 'color')
    to.fillRect(12, y + 7, 14, 3)
    to.fillStyle = ink
    to.fillText(e.name, 34, y + 13, width - 46)
    y += row
  }
  return new Promise((done, fail) => canvas.toBlob((b) => (b ? done(b) : fail(new Error('The picture could not be made.'))), 'image/png'))
}

/** The drawing with its styles in it: outside the page there is no style sheet. */
function alone(chart: SVGSVGElement, font: string): string {
  const copy = chart.cloneNode(true) as SVGSVGElement
  const from = [chart, ...chart.querySelectorAll('*')]
  for (const [i, el] of [copy, ...copy.querySelectorAll('*')].entries()) {
    const style = from[i] && getComputedStyle(from[i])
    if (style) for (const s of STYLES) el.setAttribute(s, style.getPropertyValue(s))
    el.removeAttribute('class')
  }
  copy.setAttribute('xmlns', 'http://www.w3.org/2000/svg')
  copy.setAttribute('font-family', font)
  return new XMLSerializer().serializeToString(copy)
}
