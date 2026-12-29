import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { EmptyState } from '../feedback/EmptyState'
import { reason, useFoundParents, type FoundParent } from '../host/found-parents'
import { DataTable, type DataColumn } from '../list/DataTable'
import { PAGE_SIZE } from '../list/list-state'
import { Time } from '../time/Time'
import { Button, useToast } from '../ui'

const name = (h: { id: number; name: string }) => (
  <Link to={`/hosts/${h.id}`} className="font-medium text-brand hover:underline">
    {h.name}
  </Link>
)

const COLUMNS: DataColumn<FoundParent>[] = [
  { key: 'host', header: 'Host', fixed: true, phone: 'title', render: (p) => name(p.host) },
  { key: 'parent', header: 'Reached through', render: (p) => name(p.parent) },
  { key: 'why', header: 'Why it is not certain', render: reason },
  { key: 'found', header: 'Found', render: (p) => <Time at={new Date(p.found_at * 1000).toISOString()} style="relative" /> },
]

const NONE: ReadonlySet<number> = new Set()

/** What hosts seem to be reached through, where Sentinel is not certain. */
export function FoundParents() {
  const client = useQueryClient()
  const toast = useToast()
  const maySet = can(useMe(), 'settings.manage')
  const found = useFoundParents()
  const [picked, setPicked] = useState(NONE)
  const [page, setPage] = useState(1)
  const items = found.data?.items
  const selected = items?.filter((p) => picked.has(p.id)) ?? []
  const act = useMutation({
    mutationFn: ({ yes, pairs }: { yes: boolean; pairs: FoundParent[] }) => api('POST', `/parents/found/${yes ? 'accept' : 'decline'}`, { items: pairs.map((p) => ({ host_id: p.host.id, parent_id: p.parent.id })) }),
    // No message: they leave the list, and it would cover the buttons.
    onSuccess: () => {
      setPicked(NONE)
      setPage(1)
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
          items &&
          items.length > 0 && (
            <Button variant="primary" busy={act.isPending} onClick={() => act.mutate({ yes: true, pairs: items })}>
              Accept all {items.length.toLocaleString('en-US')}
            </Button>
          )
        }
      />
      <div className="flex-1 md:min-h-72">
        <DataTable
          label="Found parents"
          noun="hosts"
          columns={[...COLUMNS, buttons]}
          hidden={[]}
          rows={items?.slice((page - 1) * PAGE_SIZE, page * PAGE_SIZE)}
          total={items?.length}
          rowKey={(p) => p.id}
          sort={null}
          onSort={() => {}}
          page={page}
          onPage={setPage}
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
            found.data?.place_known === false ? (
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
