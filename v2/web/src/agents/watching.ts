import { factsOf, nowText, type DeviceOffer } from '../devices/offers'
import type { DeviceValue } from '../devices/ports'

/** Something of a server that can be watched. */
export interface Watchable {
  key: string
  offer: DeviceOffer
  name: string
  /** How it is now, if that is known. */
  now: string | undefined
  watched: boolean
}

export interface WatchGroup {
  title: string
  items: Watchable[]
}

/** What its agent offers. What has a check already comes first, and what it
 * could have besides is in groups after that. */
export function watchables(values: DeviceValue[], offers: DeviceOffer[]): { watched: Watchable[]; more: WatchGroup[] } {
  const watched: Watchable[] = []
  const more = new Map<string, Watchable[]>()
  for (const f of factsOf(values, offers)) {
    // Ignored and gone ones are for the host's own page.
    if (f.offer?.kind !== 'agent' || !['watched', 'new', 'available'].includes(f.offer.status)) continue
    const item: Watchable = { key: f.key, offer: f.offer, name: f.name, now: f.value && nowText(f.value), watched: f.offer.status === 'watched' }
    if (item.watched) watched.push(item)
    else more.set(f.group, [...(more.get(f.group) ?? []), item])
  }
  return { watched, more: [...more].map(([title, items]) => ({ title, items })) }
}

/** What saving has to do, from the boxes that were changed. */
export function changesOf(all: Watchable[], changed: ReadonlyMap<string, boolean>): { watch: DeviceOffer[]; remove: number[] } {
  const now = all.filter((w) => (changed.get(w.key) ?? w.watched) !== w.watched)
  return {
    watch: now.filter((w) => !w.watched).map((w) => w.offer),
    remove: now.flatMap((w) => (w.watched && w.offer.service_id !== null ? [w.offer.service_id] : [])),
  }
}
