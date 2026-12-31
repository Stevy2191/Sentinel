import { useEffect, useId, useRef, useState } from 'react'
import { cx } from '../ui'
import { count, deviceLook, find, nameOf, useNetworkMap, type MapChoice, type MapView } from './map'

const MOST = 50

interface GoToProps {
  choices: MapChoice[]
  /** The map with all sites, whose devices are searched. */
  whole: number
  view: MapView
  words: string
  onWords: (words: string) => void
  onMap: (id: number) => void
  onDevice: (id: number, site: number | null) => void
}

/** Finds a site or a device and goes there. Before anything is typed, it
 * lists the sites. */
export function GoTo({ choices, whole, view, words, onWords, onMap, onDevice }: GoToProps) {
  const [open, setOpen] = useState(false)
  const [at, setAt] = useState(0)
  const box = useRef<HTMLDivElement>(null)
  const list = useRef<HTMLUListElement>(null)
  const id = useId()
  const map = useNetworkMap(open ? whole : undefined, { ...view, group: 'site', routing: false, access: true })
  const w = words.trim().toLowerCase()
  const maps = choices.filter((c) => c.name.toLowerCase().includes(w))
  const devices = map.data && w ? find(map.data, words) : []
  const items = [
    ...maps.map((c) => ({ key: `map ${c.id}`, icon: c.down > 0 ? '✕' : '✓', look: c.down > 0 ? 'text-crit' : 'text-ok', name: c.name, more: c.down > 0 ? `${c.down} down` : count(c.devices, 'device'), deep: w ? 0 : c.above.length, go: () => onMap(c.id) })),
    ...devices.map((d) => {
      const look = deviceLook(d)
      return { key: `device ${d.id}`, icon: look.icon, look: look.tone === 'ok' ? 'text-ok' : look.tone === 'crit' ? 'text-crit' : look.tone === 'warn' ? 'text-warn' : 'text-muted', name: nameOf(d), more: map.data?.sites.find((s) => s.id === d.site_id)?.name ?? '', deep: 0, go: () => onDevice(d.id, d.site_id) }
    }),
  ].slice(0, MOST)
  const chosen = Math.min(at, items.length - 1)
  const close = () => {
    setOpen(false)
    onWords('')
    setAt(0)
  }
  useEffect(() => {
    if (!open) return
    const outside = (e: PointerEvent) => void (box.current?.contains(e.target as Node) || setOpen(false))
    document.addEventListener('pointerdown', outside, true)
    return () => document.removeEventListener('pointerdown', outside, true)
  }, [open])
  useEffect(() => list.current?.children[chosen]?.scrollIntoView({ block: 'nearest' }), [chosen])
  return (
    <div ref={box} className="relative">
      <input
        type="search"
        role="combobox"
        aria-label="Go to a site or device"
        placeholder="Go to a site or device…"
        aria-expanded={open}
        aria-controls={`${id}-list`}
        aria-activedescendant={open && items[chosen] ? `${id}-${chosen}` : undefined}
        value={words}
        onFocus={() => setOpen(true)}
        onClick={() => setOpen(true)}
        onChange={(e) => {
          onWords(e.target.value)
          setAt(0)
          setOpen(true)
        }}
        onKeyDown={(e) => {
          if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
            e.preventDefault()
            setAt(Math.max(0, Math.min(items.length - 1, chosen + (e.key === 'ArrowDown' ? 1 : -1))))
          }
          if (e.key === 'Enter' && items[chosen]) {
            items[chosen].go()
            close()
            e.currentTarget.blur()
          }
          if (e.key === 'Escape') close()
        }}
        className="h-10 w-60 rounded-md border border-line bg-bg px-3 text-sm text-fg max-md:w-full"
      />
      {open && (
        <ul ref={list} id={`${id}-list`} role="listbox" aria-label="Sites and devices" className="absolute left-0 top-full z-30 mt-1 max-h-96 w-80 max-w-[calc(100vw-2rem)] overflow-y-auto rounded-lg border border-line bg-surface p-1 shadow-2xl">
          {items.map((i, n) => (
            <li
              key={i.key}
              id={`${id}-${n}`}
              role="option"
              aria-selected={n === chosen}
              onPointerMove={() => setAt(n)}
              onClick={() => {
                i.go()
                close()
              }}
              className={cx('flex cursor-pointer items-center gap-2 rounded px-2 py-1.5 text-sm', n === chosen && 'bg-raised')}
              style={{ paddingLeft: `${0.5 + i.deep * 0.75}rem` }}
            >
              <span aria-hidden className={i.look}>
                {i.icon}
              </span>
              <span className="min-w-0 truncate">{i.name}</span>
              <span className="ml-auto whitespace-nowrap pl-3 text-xs text-muted">{i.more}</span>
            </li>
          ))}
          {items.length === 0 && <li className="px-2 py-1.5 text-sm text-muted">{map.isLoading ? 'Looking…' : 'Nothing found'}</li>}
        </ul>
      )}
    </div>
  )
}
