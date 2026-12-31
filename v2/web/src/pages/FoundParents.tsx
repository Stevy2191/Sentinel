import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { EmptyState } from '../feedback/EmptyState'
import { reason, useFoundParents, type FoundParent } from '../host/found-parents'
import { DataTable, type DataColumn } from '../list/DataTable'
import { SiftBar } from '../list/SiftBar'
import type { Facet } from '../list/sift'
import { useSifted } from '../list/use-sifted'
import { Time } from '../time/Time'
import { Button, useToast } from '../ui'

const name = (h: { id: number; name: string }) => (
  <Link to={`/hosts/${h.id}`} className="font-medium text-brand hover:underline">
    {h.name}
  </Link>
)

const COLUMNS: DataColumn<FoundParent>[] = [
  { key: 'host', header: 'Host', fixed: true, phone: 'title', value: (p) => p.host.name, render: (p) => name(p.host) },
  { key: 'parent', header: 'Reached through', value: (p) => p.parent.name, render: (p) => name(p.parent) },
  { key: 'why', header: 'Why it is not certain', value: reason, render: reason },
  { key: 'found', header: 'Found', value: (p) => p.found_at, render: (p) => <Time at={new Date(p.found_at * 1000).toISOString()} style="relative" /> },
]

const FACETS: Facet<FoundParent>[] = [
  { key: 'parent', label: 'Reached through', of: (p) => ({ key: String(p.parent.id), name: p.parent.name }) },
  { key: 'why', label: 'Why', of: (p) => ({ key: p.basis ?? p.source, name: reason(p) }) },
]
const SEARCH = (p: FoundParent) => [p.host.name, p.parent.name]

const NONE: ReadonlySet<number> = new Set()

/** What hosts seem to be reached through, where Sentinel is not certain. */
export function FoundParents() {
  const client = useQueryClient()
  const toast = useToast()
  const maySet = can(useMe(), 'settings.manage')
  const found = useFoundParents()
  const [picked, setPicked] = useState(NONE)
  const items = found.data?.items
  const list = useSifted({ rows: items, columns: COLUMNS, facets: FACETS, search: SEARCH })
  // Nothing happens to those that the filters hide.
  const selected = list.matching.filter((p) => picked.has(p.id))
  const all = list.matching
  const act = useMutation({
    mutationFn: ({ yes, pairs }: { yes: boolean; pairs: FoundParent[] }) => api('POST', `/parents/found/${yes ? 'accept' : 'decline'}`, { items: pairs.map((p) => ({ host_id: p.host.id, parent_id: p.parent.id })) }),
    // No message: they leave the list, and it would cover the buttons.
    onSuccess: () => {
      setPicked(NONE)
    },
    onError: (e) => toast.push({ kind: 'error', title: 'Nothing was changed', detail: e.message }),
    onSettled: () => client.invalidateQueries(),
  })
  const buttons: DataColumn<FoundParent> = {
    key: 'actions',
    header: '',
    className: 'whitespace-nowrap text-right',
    render: (p) => (
      <span className="inline-flex gap-2">
        <Button size="sm" aria-label={`${p.host.name} is reached through ${p.parent.name}`} disabled={act.isPending} onClick={() => act.mutate({ yes: true, pairs: [p] })}>
          Correct
        </Button>
        <Button size="sm" aria-label={`${p.host.name} is not reached through ${p.parent.name}`} disabled={act.isPending} onClick={() => act.mutate({ yes: false, pairs: [p] })}>
          Wrong
        </Button>
      </span>
    ),
  }
  return (
    <div className="flex flex-col gap-4 md:h-full">
      <PageHeader
        title="Reached through?"
        actions={
          all.length > 0 && (
            <Button variant="primary" busy={act.isPending} onClick={() => act.mutate({ yes: true, pairs: all })}>
              Accept all {all.length.toLocaleString('en-US')}
            </Button>
          )
        }
      />
      {!!items?.length && <SiftBar label="Filter the found parents" placeholder="Host or what it is reached through" bar={list.bar} columns={COLUMNS} />}
      <div className="flex-1 md:min-h-72">
        <DataTable
          label="Found parents"
          noun="hosts"
          columns={[...COLUMNS, buttons]}
          hidden={[]}
          {...list.table}
          rowKey={(p) => p.id}
          error={found.error}
          onRetry={() => void found.refetch()}
          selection={{ selected: new Set(selected.map((p) => p.id)), onChange: setPicked, nameOf: (id) => items?.find((p) => p.id === id)?.host.name ?? '' }}
          actions={
            selected.length > 0 && (
              <>
                <span className="tabular-nums">{selected.length.toLocaleString('en-US')} selected</span>
                <Button size="sm" variant="ghost" onClick={() => setPicked(NONE)}>
                  Clear
                </Button>
                <Button size="sm" disabled={act.isPending} onClick={() => act.mutate({ yes: true, pairs: selected })}>
                  {selected.length} correct
                </Button>
                <Button size="sm" disabled={act.isPending} onClick={() => act.mutate({ yes: false, pairs: selected })}>
                  {selected.length} wrong
                </Button>
              </>
            )
          }
          empty={
            list.on && items?.length ? (
              <EmptyState title="Nothing matches" action={<Button onClick={list.clear}>Show all</Button>} />
            ) : found.data?.place_known === false ? (
              <EmptyState title="Sentinel does not know where to begin">
                Open the first device of a site, such as its firewall, and choose How it is connected.
                {maySet && (
                  <>
                    {' '}
                    Where Sentinel itself is, say{' '}
                    <Link to="/admin/system" className="text-brand hover:underline">
                      what it is plugged into
                    </Link>
                    .
                  </>
                )}
              </EmptyState>
            ) : (
              <EmptyState title="Nothing to check" />
            )
          }
        />
      </div>
    </div>
  )
}
