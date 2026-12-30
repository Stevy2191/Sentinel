import { useState, type ReactNode } from 'react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { usePorts } from '../devices/ports'
import type { HostStatus, PageOf } from '../status/types'
import { cx } from '../ui'
import { browse, type Item } from './browse'
import { MAX_VALUES, type GraphValue } from './graphs'

const FIELD = 'h-9 w-full shrink-0 rounded-md border border-line bg-bg px-3 text-sm placeholder:text-muted/70'
/** Fewer ports need no search. */
const SEARCH_FROM = 12

/** Step one: whose graphs. */
export function DeviceList({ onPick }: { onPick: (host: HostStatus) => void }) {
  const [typed, setTyped] = useState('')
  const q = typed.trim()
  const hosts = useQuery({
    queryKey: ['graphs', 'hosts', q],
    queryFn: ({ signal }) => api<PageOf<HostStatus>>('GET', `/status/hosts?${q ? `q=${encodeURIComponent(q)}&` : ''}sort=name&limit=100`, undefined, signal),
    placeholderData: keepPreviousData,
  })
  return (
    <>
      <input type="search" aria-label="Find a device" placeholder="Find a device" className={FIELD} value={typed} onChange={(e) => setTyped(e.target.value)} />
      <ul aria-label="Devices" className="-mx-2 min-h-0 flex-1 overflow-y-auto">
        {hosts.data?.items.map((h) => (
          <li key={h.id}>
            <button type="button" className="w-full rounded-md px-2 py-1.5 text-left text-sm hover:bg-raised" onClick={() => onPick(h)}>
              <span className="block truncate font-medium">{h.name}</span>
              <span className="block truncate text-xs text-muted">{h.address ?? h.dns_name}</span>
            </button>
          </li>
        ))}
        {hosts.data?.items.length === 0 && <li className="px-2 py-1.5 text-sm text-muted">Nothing has this name.</li>}
      </ul>
    </>
  )
}

interface BrowseListProps {
  host: number
  /** In the graph now. */
  series: number[]
  onShow: (values: GraphValue[]) => void
  onAdd: (values: GraphValue[]) => void
}

/** Step two: what of it. A click shows it alone, + adds it to the graph. */
export function BrowseList({ host, series, onShow, onAdd }: BrowseListProps) {
  const values = useQuery({ queryKey: ['graphs', 'values', 'host', host], queryFn: ({ signal }) => api<GraphValue[]>('GET', `/graphs/values?host=${host}`, undefined, signal) })
  const ports = usePorts(host)
  const [find, setFind] = useState('')
  const [open, setOpen] = useState(false)
  if (values.isPending || ports.isPending) return <div className="h-40 animate-pulse rounded bg-raised" />
  const all = browse(values.data ?? [], (ports.data ?? []).filter((p) => !p.gone))
  const isIn = (i: Item) => i.values.length > 0 && i.values.every((v) => series.includes(v.id))
  const row = (i: Item, inner?: boolean) => {
    const here = isIn(i)
    const room = series.length + i.values.filter((v) => !series.includes(v.id)).length <= MAX_VALUES
    return (
      <span className={cx('group flex items-center rounded-md', here ? 'bg-raised' : 'hover:bg-raised/60')}>
        <button type="button" aria-pressed={here} className={cx('flex min-w-0 flex-1 items-baseline gap-2 py-1.5 pl-2 text-left text-sm', inner && 'pl-5')} onClick={() => onShow(i.values)}>
          <span className={cx('shrink-0', here && 'font-semibold', inner && !here && 'text-muted')}>{i.name}</span>
          {i.detail && (
            <span className="truncate text-xs text-muted" title={i.detail}>
              {i.detail}
            </span>
          )}
        </button>
        {series.length > 0 && !here && room && (
          <button type="button" title="Add to the graph" aria-label={`Add ${i.name} to the graph`} className="px-2.5 py-1.5 text-sm font-semibold text-brand hover:text-fg" onClick={() => onAdd(i.values)}>
            +
          </button>
        )}
      </span>
    )
  }
  const words = find.trim().toLowerCase()
  const shown = all.ports.filter((p) => `${p.name} ${p.detail ?? ''}`.toLowerCase().includes(words))
  return (
    <div className="-mx-2 min-h-0 flex-1 space-y-4 overflow-y-auto">
      {all.health.length > 0 && (
        <Group title="Device">
          {all.health.map((i) => (
            <li key={i.key}>{row(i)}</li>
          ))}
        </Group>
      )}
      {all.ports.length > 0 && (
        <Group title="Ports" top={all.ports.length >= SEARCH_FROM && <div className="px-2 pb-1"><input type="search" aria-label="Find a port" placeholder="Number or name" className={FIELD} value={find} onChange={(e) => setFind(e.target.value)} /></div>}>
          {shown.map((p) => (
            <li key={p.key}>
              {row(p)}
              {p.more.length > 1 && p.more.some(isIn) && (
                <ul aria-label={`More of ${p.name}`}>
                  {p.more.map((m) => (
                    <li key={m.key}>{row(m, true)}</li>
                  ))}
                </ul>
              )}
            </li>
          ))}
          {shown.length === 0 && <li className="px-2 py-1.5 text-sm text-muted">No port has this name.</li>}
        </Group>
      )}
      {all.checks.length > 0 && (
        <Group title="Checks">
          {all.checks.map((i) => (
            <li key={i.key}>{row(i)}</li>
          ))}
        </Group>
      )}
      {all.rest.length > 0 && (
        <section>
          <button type="button" aria-expanded={open} className="px-2 text-sm text-brand hover:underline" onClick={() => setOpen(!open)}>
            {open ? 'Less' : `More (${all.rest.length})`}
          </button>
          {open && (
            <ul aria-label="More" className="mt-1">
              {all.rest.map((i) => (
                <li key={i.key}>{row(i)}</li>
              ))}
            </ul>
          )}
        </section>
      )}
    </div>
  )
}

function Group({ title, top, children }: { title: string; top?: ReactNode; children: ReactNode }) {
  return (
    <section>
      <h3 className="px-2 pb-1 text-xs font-medium text-muted">{title}</h3>
      {top}
      <ul aria-label={title}>{children}</ul>
    </section>
  )
}
