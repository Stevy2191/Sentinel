import { useEffect, useId, useRef, useState, type ReactNode } from 'react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { useNavigate } from 'react-router'
import { api } from '../api/client'
import { useMe } from '../auth/session'
import { searchLine } from '../feedback/fun'
import { helpPath, useHelp } from '../help/data'
import { useFolders } from '../inventory/queries'
import { useFun } from '../prefs/prefs'
import { StateBadge } from '../status/StateBadge'
import type { HostStatus, PageOf, ServiceStatus } from '../status/types'
import { cx } from '../ui'
import { findFolders, findPages, step, type Hit } from './search'

const FEW = 6

/** Finds hosts, services, folders, pages and Help articles. */
export function SearchDialog({ onClose }: { onClose: () => void }) {
  const me = useMe()
  const navigate = useNavigate()
  const id = useId()
  const dialog = useRef<HTMLDialogElement>(null)
  const list = useRef<HTMLDivElement>(null)
  const [text, setText] = useState('')
  const [asked, setAsked] = useState('')
  const [at, setAt] = useState(0)
  const query = text.trim()
  const joke = useFun() ? searchLine(query) : undefined

  useEffect(() => dialog.current?.showModal(), [])
  useEffect(() => {
    const t = setTimeout(() => setAsked(query), 150)
    return () => clearTimeout(t)
  }, [query])

  const q = encodeURIComponent(asked)
  const options = { enabled: asked !== '', placeholderData: keepPreviousData, staleTime: 10_000 }
  const hosts = useQuery({ queryKey: ['search', 'hosts', asked], queryFn: ({ signal }) => api<PageOf<HostStatus>>('GET', `/status/hosts?q=${q}&outside=false&sort=name&limit=${FEW}`, undefined, signal), ...options })
  const services = useQuery({ queryKey: ['search', 'services', asked], queryFn: ({ signal }) => api<PageOf<ServiceStatus>>('GET', `/status/services?q=${q}&outside=false&limit=${FEW}`, undefined, signal), ...options })
  const outside = useQuery({ queryKey: ['search', 'outside', asked], queryFn: ({ signal }) => api<PageOf<HostStatus>>('GET', `/status/hosts?q=${q}&outside=true&sort=name&limit=${FEW}`, undefined, signal), ...options })
  const folders = useFolders()
  const help = useHelp()

  // While newer answers are on their way the old ones stay, but an emptied
  // box shows nothing.
  const found = query === '' ? [] : [...(hosts.data?.items ?? [])]
  const running = query === '' ? [] : [...(services.data?.items ?? [])]
  const others = query === '' ? [] : [...(outside.data?.items ?? [])]
  const state = new Map<string, ReactNode>([
    ...[...found, ...others].map((h) => [`h${h.id}`, <StateBadge key="s" of="host" state={h.state} soft={h.soft} services={h.services} />] as const),
    ...running.map((s) => [`s${s.id}`, <StateBadge key="s" of="service" state={s.state} soft={s.soft} />] as const),
  ])
  const more = (group: 'Hosts' | 'Services', page: PageOf<unknown> | undefined): Hit[] =>
    query !== '' && page && page.total > FEW ? [{ group, key: `all-${group}`, to: `/${group.toLowerCase()}?q=${q}`, title: `All ${page.total} ${group.toLowerCase()} that match` }] : []
  const hits: Hit[] = [
    ...found.map((h): Hit => ({ group: 'Hosts', key: `h${h.id}`, to: `/hosts/${h.id}`, title: h.name, detail: h.address ?? h.dns_name ?? undefined })),
    ...more('Hosts', hosts.data),
    ...running.map((s): Hit => ({ group: 'Services', key: `s${s.id}`, to: `/services/${s.id}`, title: s.name, detail: `on ${s.host.name}` })),
    ...more('Services', services.data),
    ...others.map((h): Hit => ({ group: 'Outside services', key: `h${h.id}`, to: `/hosts/${h.id}`, title: h.name, detail: h.address ?? h.dns_name ?? undefined })),
    ...(query === '' ? [] : findFolders(query, folders.data ?? [])),
    ...findPages(query, me),
    ...(query === '' ? [] : [{ group: 'On the network', key: 'find', to: `/tools/find?q=${encodeURIComponent(query)}`, title: `Find “${query}”`, detail: 'where it is plugged in' } satisfies Hit]),
    ...(query === '' ? [] : (help.data?.search(query, 5) ?? []).map((h): Hit => ({ group: 'Help', key: `?${h.article.slug}`, to: helpPath(h.article.slug, h.section.id), title: h.article.title, detail: h.section.title || undefined }))),
  ]
  const now = Math.min(at, Math.max(0, hits.length - 1))
  const failed = query !== '' && (hosts.isError || services.isError || outside.isError)
  const busy = query !== '' && (query !== asked || hosts.isFetching || services.isFetching || outside.isFetching)

  useEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' })
  }, [now])

  const go = (hit: Hit) => {
    onClose()
    void navigate(hit.to)
  }
  return (
    <dialog
      ref={dialog}
      aria-label="Search"
      onClose={onClose}
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose()
      }}
      className="mx-auto mt-[10vh] w-[calc(100%-2rem)] max-w-2xl overflow-hidden rounded-xl border border-line bg-surface p-0 text-fg shadow-2xl backdrop:bg-black/60"
    >
      <input
        type="search"
        role="combobox"
        aria-label="Search for"
        aria-expanded={hits.length > 0}
        aria-controls={`${id}-list`}
        aria-activedescendant={hits.length > 0 ? `${id}-${now}` : undefined}
        aria-autocomplete="list"
        autoComplete="off"
        spellCheck={false}
        maxLength={200}
        value={text}
        placeholder="A name, an IP address, or a question"
        onChange={(e) => {
          setText(e.target.value)
          setAt(0)
        }}
        onKeyDown={(e) => {
          if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
            e.preventDefault()
            setAt(step(now, e.key === 'ArrowDown' ? 1 : -1, hits.length))
          }
          if (e.key === 'Enter' && !e.nativeEvent.isComposing) {
            e.preventDefault()
            const hit = hits[now]
            // Not on an answer to what was typed before, or one that may still
            // move. Hosts come first, so they need not wait for services.
            const waiting = hit?.group === 'Hosts' ? query !== asked || hosts.isFetching : busy
            if (hit && !waiting) go(hit)
          }
          if (e.key === 'Escape') {
            // The browser would only empty the box.
            e.preventDefault()
            onClose()
          }
        }}
        className="w-full border-b border-line bg-transparent px-5 py-4 text-base outline-none placeholder:text-muted/70 focus-visible:ring-0 focus-visible:ring-offset-0"
      />
      <div ref={list} id={`${id}-list`} role="listbox" aria-label="Found" className="max-h-[60vh] overflow-y-auto p-2">
        {hits.map((hit, n) => (
          <div key={hit.key} role="presentation">
            {hits[n - 1]?.group !== hit.group && (
              <p aria-hidden className="px-3 pb-1 pt-3 text-xs font-semibold uppercase tracking-wider text-muted">
                {hit.group}
              </p>
            )}
            {/* The keyboard stays in the box, which moves the selection. */}
            <div
              id={`${id}-${n}`}
              role="option"
              aria-selected={n === now}
              tabIndex={-1}
              onPointerMove={() => setAt(n)}
              onClick={() => go(hit)}
              className={cx('flex cursor-pointer items-center gap-3 rounded-md px-3 py-2 text-sm', n === now && 'bg-nav-active')}
            >
              <span className="min-w-0 flex-1 truncate">
                <span className="font-medium">{hit.title}</span>
                {hit.detail && <span className={n === now ? 'opacity-80' : 'text-muted'}> {hit.detail}</span>}
              </span>
              {state.get(hit.key)}
            </div>
          </div>
        ))}
      </div>
      <p role="status" className="border-t border-line px-5 py-2.5 text-xs text-muted">
        {failed ? 'Hosts and services could not be searched.' : joke ? joke : busy ? 'Searching…' : hits.every((h) => h.key === 'find') ? `Nothing found for “${query}”.` : '↑ ↓ to choose, Enter to open, Esc to close'}
      </p>
    </dialog>
  )
}
