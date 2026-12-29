// The small town on the home page: which building hangs on which, and what
// Sentinel would send when some are taken down.
export interface Building {
  name: string
  /** What it is reached through. */
  parent: string | null
  address: string
  drawing: 'house' | 'gate' | 'office' | 'rack' | 'tallRack' | 'annex' | 'mast' | 'shed'
  /** Row and column on a phone, where they stand in two rows of four. */
  phone: [row: 0 | 1, column: number]
}

/** From left to right. The names are those of the demo data. */
export const TOWN: Building[] = [
  { name: 'branch-rtr-01', parent: 'fw-hq-01', address: '10.20.70.1', drawing: 'house', phone: [1, 0] },
  { name: 'fw-hq-01', parent: 'core-sw-01', address: '10.20.0.1', drawing: 'gate', phone: [0, 0] },
  { name: 'core-sw-01', parent: null, address: '10.20.0.2', drawing: 'office', phone: [0, 1] },
  { name: 'app-01', parent: 'core-sw-01', address: '10.20.4.11', drawing: 'rack', phone: [0, 2] },
  { name: 'sql-01', parent: 'core-sw-01', address: '10.20.61.21', drawing: 'tallRack', phone: [0, 3] },
  { name: 'annex-dist-01', parent: 'core-sw-01', address: '10.20.40.2', drawing: 'annex', phone: [1, 1] },
  { name: 'annex-ap-01', parent: 'annex-dist-01', address: '10.20.40.20', drawing: 'mast', phone: [1, 2] },
  { name: 'annex-fs-01', parent: 'annex-dist-01', address: '10.20.40.31', drawing: 'shed', phone: [1, 3] },
]

/** Everything a building is reached through, the nearest first. */
export function above(name: string): string[] {
  const parent = TOWN.find((b) => b.name === name)?.parent
  return parent ? [parent, ...above(parent)] : []
}

/** Everything reached through a building. */
export const behind = (name: string) => TOWN.map((b) => b.name).filter((other) => above(other).includes(name))

/** Clicking a building: takes it down, or brings back what keeps it dark. */
export function toggle(cut: ReadonlySet<string>, name: string): Set<string> {
  const next = new Set(cut)
  const blocker = above(name)
    .reverse()
    .find((a) => cut.has(a))
  if (blocker) next.delete(blocker)
  else if (!next.delete(name)) next.add(name)
  return next
}

/** `down` gets a message each; `unreachable` is held back. */
export function outage(cut: ReadonlySet<string>): { down: string[]; unreachable: string[] } {
  const names = TOWN.map((b) => b.name)
  const hidden = (name: string) => above(name).some((a) => cut.has(a))
  return { down: names.filter((n) => cut.has(n) && !hidden(n)), unreachable: names.filter(hidden) }
}
