import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { Confirm } from '../feedback/Confirm'
import { EmptyState } from '../feedback/EmptyState'
import { roughly, useRetired, type RetiredHost } from '../host/retired'
import { RetiredDaysDialog } from '../host/RetiredDaysDialog'
import { DataTable, type DataColumn } from '../list/DataTable'
import { SiftBar } from '../list/SiftBar'
import type { Facet } from '../list/sift'
import { useSifted } from '../list/use-sifted'
import { Time } from '../time/Time'
import { Button, useToast } from '../ui'

const COLUMNS: DataColumn<RetiredHost>[] = [
  {
    key: 'name',
    header: 'Host',
    phone: 'title',
    fixed: true,
    value: (h) => h.name,
    render: (h) => (
      <Link to={`/hosts/${h.id}`} className="font-medium text-brand hover:underline">
        {h.name}
      </Link>
    ),
  },
  { key: 'address', header: 'Address', value: (h) => h.address ?? h.dns_name, render: (h) => <span className="font-mono text-xs">{h.address ?? h.dns_name ?? '—'}</span> },
  { key: 'site', header: 'Site', value: (h) => h.site, render: (h) => h.site ?? '—' },
  { key: 'since', header: 'Down since', value: (h) => Date.parse(h.since), render: (h) => <><Time at={h.since} style="day" /> <span className="text-muted">(<Time at={h.since} style="relative" />)</span></> },
  { key: 'up', header: 'Was up for', value: (h) => h.up_seconds ?? 0, render: (h) => (h.up_seconds === null ? 'Never up' : roughly(h.up_seconds)) },
  { key: 'services', header: 'Services', value: (h) => h.services, render: (h) => <span className="tabular-nums">{h.services}</span> },
]

const FACETS: Facet<RetiredHost>[] = [
  { key: 'site', label: 'Site', of: (h) => (h.site ? { key: h.site, name: h.site } : null) },
  { key: 'up', label: 'Was up', of: (h) => (h.up_seconds === null ? { key: 'never', name: 'Never' } : { key: 'once', name: 'Before' }) },
]
const SEARCH = (h: RetiredHost) => [h.name, h.address, h.dns_name, h.site]
const LONGEST = { key: 'since', dir: 'asc' } as const

const NONE: ReadonlySet<number> = new Set()

/** Hosts that are down for so long that they are likely gone. A person keeps
 * or removes them. */
export function RetiredHosts() {
  const client = useQueryClient()
  const toast = useToast()
  const maySet = can(useMe(), 'settings.manage')
  const retired = useRetired()
  const [picked, setPicked] = useState(NONE)
  const [removing, setRemoving] = useState<RetiredHost[]>()
  const [setting, setSetting] = useState(false)
  const items = retired.data?.items
  const list = useSifted({ rows: items, columns: COLUMNS, facets: FACETS, search: SEARCH, usual: LONGEST })
  // Not those that came back, or that the filters hide.
  const selected = list.matching.filter((h) => picked.has(h.id))
  const many = (n: number) => (n === 1 ? '1 host' : `${n.toLocaleString('en-US')} hosts`)
  const act = useMutation({
    mutationFn: ({ what, hosts }: { what: 'keep' | 'remove'; hosts: RetiredHost[] }) => api('POST', `/hosts/retired/${what}`, { host_ids: hosts.map((h) => h.id) }),
    // No message: the hosts leave the list, and it would cover the buttons.
    onSuccess: () => {
      setPicked(NONE)
      setRemoving(undefined)
    },
    onError: (e, { what }) => {
      if (what === 'keep') toast.push({ kind: 'error', title: 'Nothing was changed', detail: e.message })
    },
    onSettled: () => client.invalidateQueries(),
  })
  const days = retired.data?.days
  const remove = (hosts: RetiredHost[]) => {
    act.reset()
    setRemoving(hosts)
  }
  const buttons: DataColumn<RetiredHost> = {
    key: 'actions',
    header: '',
    className: 'whitespace-nowrap text-right',
    render: (h) => (
      <span className="inline-flex gap-2">
        <Button size="sm" aria-label={`Keep ${h.name}`} disabled={act.isPending} onClick={() => act.mutate({ what: 'keep', hosts: [h] })}>
          Keep
        </Button>
        <Button size="sm" aria-label={`Remove ${h.name}`} onClick={() => remove([h])}>
          Remove…
        </Button>
      </span>
    ),
  }
  return (
    <div className="flex flex-col gap-4 md:h-full">
      <PageHeader title="Retired hosts?" detail={days && `Down for ${days} days or longer`} actions={maySet && days && <Button onClick={() => setSetting(true)}>Change the {days} days</Button>} />
      {!!items?.length && <SiftBar label="Filter the retired hosts" placeholder="Host, address or site" bar={list.bar} columns={COLUMNS} />}
      <div className="flex-1 md:min-h-72">
        <DataTable
          label="Retired hosts"
          noun="hosts"
          columns={[...COLUMNS, buttons]}
          hidden={[]}
          {...list.table}
          rowKey={(h) => h.id}
          error={retired.error}
          onRetry={() => void retired.refetch()}
          selection={{ selected: new Set(selected.map((h) => h.id)), onChange: setPicked, nameOf: (id) => items?.find((h) => h.id === id)?.name ?? '' }}
          actions={
            selected.length > 0 && (
              <>
                <span className="tabular-nums">{selected.length.toLocaleString('en-US')} selected</span>
                <Button size="sm" variant="ghost" onClick={() => setPicked(NONE)}>
                  Clear
                </Button>
                <Button size="sm" disabled={act.isPending} onClick={() => act.mutate({ what: 'keep', hosts: selected })}>
                  Keep {selected.length}
                </Button>
                <Button size="sm" onClick={() => remove(selected)}>
                  Remove {selected.length}…
                </Button>
              </>
            )
          }
          empty={list.on && items?.length ? <EmptyState title="No host matches" action={<Button onClick={list.clear}>Show all hosts</Button>} /> : <EmptyState title="No host has been down that long" joke="Nobody is ready for the rocking chair yet." />}
        />
      </div>
      {removing && (
        <Confirm title={removing.length === 1 ? `Remove ${removing[0]?.name}?` : `Remove ${many(removing.length)}?`} action="Remove" busy={act.isPending} error={act.error} onConfirm={() => act.mutate({ what: 'remove', hosts: removing })} onClose={() => setRemoving(undefined)}>
          {removing.length === 1 ? 'The host, its services and their measurements are deleted.' : 'The hosts, their services and their measurements are deleted.'} The outage history stays.
        </Confirm>
      )}
      {setting && days && <RetiredDaysDialog days={days} onClose={() => setSetting(false)} />}
    </div>
  )
}
