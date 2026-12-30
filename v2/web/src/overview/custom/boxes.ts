// Overview pages that people put together themselves: what a box can show,
// and how big it is. Developer notes: v2/docs/dev/overview-pages.md.

/** A box on the grid: 12 columns, as many rows as it takes. */
export interface PageBox {
  show: string
  style: string
  x: number
  y: number
  w: number
  h: number
  /** The words of a note. */
  text?: string
  /** The saved graph it shows. */
  graph?: number
}

export interface OverviewPage {
  id: number
  name: string
  shared: boolean
  mine: boolean
  owner: string
  boxes: PageBox[]
}

export const COLUMNS = 12
/** Of a row and of the room between two, in pixels. */
export const ROW = 64
export const GAP = 16
export const TALLEST = 20
export const MAX_BOXES = 40

/** Parts of `GET /overview/boxes`. */
export type PartName = 'counts' | 'names' | 'day' | 'week' | 'limits' | 'map'

export interface Style {
  key: string
  name: string
  /** Its size at first: columns and rows. */
  size: [w: number, h: number]
  /** After "Hosts" or "Services", in the title of a box. */
  says?: string
  /** It says the numbers itself, so its heading does not. */
  total?: boolean
  /** What the server must send for it (hosts and services). */
  part?: PartName
}

export interface Topic {
  key: string
  name: string
  styles: Style[]
}

const EITHER: Style[] = [
  { key: 'kinds', name: 'By kind', says: ' by kind', size: [6, 4], part: 'counts' },
  { key: 'sites', name: 'By site, bars', says: ' by site', size: [4, 4], part: 'counts' },
  { key: 'sitetiles', name: 'By site, tiles', says: ' by site', size: [6, 4], part: 'counts' },
  { key: 'ring', name: 'Ring', size: [3, 4], total: true, part: 'counts' },
  { key: 'number', name: 'Big number', size: [3, 3], total: true, part: 'counts' },
  { key: 'bar', name: 'One bar', size: [4, 3], total: true, part: 'counts' },
  { key: 'names', name: 'Names in trouble', says: ' in trouble', size: [6, 4], part: 'names' },
  { key: 'day', name: 'Last 24 hours', says: ', last 24 hours', size: [6, 4], part: 'day' },
  { key: 'week', name: 'Past week', says: ', past week', size: [6, 4], part: 'week' },
  { key: 'limits', name: 'Closest to limits', says: ' closest to limits', size: [5, 4], part: 'limits' },
  { key: 'blocks', name: 'Heat map', says: ' by site', size: [6, 4], part: 'map' },
  { key: 'table', name: 'Table by site', says: ' by site', size: [5, 4], part: 'counts' },
]

export const TOPICS: Topic[] = [
  { key: 'hosts', name: 'Hosts', styles: EITHER },
  { key: 'services', name: 'Services', styles: EITHER },
  {
    key: 'problems',
    name: 'Problems',
    styles: [
      { key: 'list', name: 'Active problems', size: [8, 4] },
      { key: 'chart', name: 'Open problems over time', size: [8, 4] },
      { key: 'noisiest', name: 'Noisiest checks', size: [4, 4] },
      { key: 'fixed', name: 'Recently fixed', size: [6, 4] },
    ],
  },
  {
    key: 'sites',
    name: 'Sites',
    styles: [
      { key: 'health', name: 'Every site by category', size: [6, 5] },
      { key: 'availability', name: 'Availability by site', size: [6, 4] },
      { key: 'categories', name: 'Availability by category', size: [6, 4] },
    ],
  },
  {
    key: 'outside',
    name: 'Outside services',
    styles: [
      { key: 'names', name: 'Names', size: [6, 2] },
      { key: 'number', name: 'Big number', size: [3, 3], total: true },
    ],
  },
  { key: 'downtime', name: 'Planned downtime', styles: [{ key: 'list', name: 'Now and next', size: [6, 3] }] },
  { key: 'graph', name: 'Graphs', styles: [] },
  {
    key: 'extras',
    name: 'Clock and notes',
    styles: [
      { key: 'clock', name: 'Clock', size: [3, 2] },
      { key: 'note', name: 'Note', size: [4, 2] },
    ],
  },
]

/** The size of a box with a saved graph. */
export const GRAPH_SIZE: [number, number] = [6, 4]

export const topicOf = (box: Pick<PageBox, 'show'>) => TOPICS.find((t) => t.key === box.show)
export const styleOf = (box: Pick<PageBox, 'show' | 'style'>) => topicOf(box)?.styles.find((s) => s.key === box.style)

/** What a box is called: "Hosts by site", "Recently fixed". */
export function titleOf(box: Pick<PageBox, 'show' | 'style'>): string {
  const topic = topicOf(box)
  if (!topic) return 'Unknown box'
  if (['hosts', 'services', 'outside', 'downtime', 'graph'].includes(topic.key)) return topic.name + (styleOf(box)?.says ?? '')
  return styleOf(box)?.name ?? topic.name
}

/** A page to start from. */
export const FIRST: PageBox[] = [
  { show: 'hosts', style: 'ring', x: 0, y: 0, w: 3, h: 4 },
  { show: 'hosts', style: 'sites', x: 3, y: 0, w: 4, h: 4 },
  { show: 'services', style: 'limits', x: 7, y: 0, w: 5, h: 4 },
  { show: 'services', style: 'kinds', x: 0, y: 4, w: 6, h: 4 },
  { show: 'services', style: 'day', x: 6, y: 4, w: 6, h: 4 },
  { show: 'problems', style: 'list', x: 0, y: 8, w: 12, h: 4 },
]

/** What the boxes about hosts and services need, as the server wants it;
 * empty when there are none. The counts are in every title. */
export function needs(boxes: Array<Pick<PageBox, 'show' | 'style'>>): string {
  const of = (show: string) => {
    const parts = boxes.filter((b) => b.show === show).map((b) => styleOf(b)?.part)
    return parts.length === 0 ? '' : [...new Set(['counts', ...parts.filter((p) => p !== undefined)])].sort().join()
  }
  return ['hosts', 'services']
    .map((show) => [show, of(show)] as const)
    .filter(([, parts]) => parts)
    .map(([show, parts]) => `${show}=${parts}`)
    .join('&')
}
