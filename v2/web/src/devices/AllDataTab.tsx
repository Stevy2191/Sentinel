import { useMemo, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import type { GraphValue } from '../graphs/graphs'
import { DeleteServiceDialog } from '../service/DeleteServiceDialog'
import { Time } from '../time/Time'
import { Button, Card, Modal, Select, Table, TextInput, useToast, type Column } from '../ui'
import { Chip } from '../ui/Chip'
import { GROUP_TITLES, factsOf, nowText, rangeText, useDecide, useOffers, type Decision, type DeviceOffer, type DeviceOffers, type Fact } from './offers'
import { useDeviceValues } from './ports'

const LINK = 'text-brand hover:underline'

const SHOW: Record<string, (f: Fact) => boolean> = {
  '': (f) => f.offer?.status !== 'gone',
  watched: (f) => f.offer?.status === 'watched',
  not: (f) => f.offer?.status === 'available' || f.offer?.status === 'new',
  ignored: (f) => f.offer?.status === 'ignored',
  gone: (f) => f.offer?.status === 'gone',
}

const groups = GROUP_TITLES.map((title) => ({ title, has: (f: Fact) => f.group === title }))

/** Everything a device tells, and which of it is watched. */
export function AllDataTab({ host, name }: { host: number; name: string }) {
  const values = useDeviceValues(host)
  const offers = useOffers(host)
  const drawn = useQuery({ queryKey: ['graphs', 'values', 'host', host], queryFn: ({ signal }) => api<GraphValue[]>('GET', `/graphs/values?host=${host}`, undefined, signal) }).data
  const toast = useToast()
  const mayEdit = can(useMe(), 'inventory.edit')
  const [q, setQ] = useState('')
  const [show, setShow] = useState('')
  const [ignoring, setIgnoring] = useState<DeviceOffer[] | null>(null)
  const decide = useDecide(host)
  const facts = useMemo(() => factsOf(values.data ?? [], offers.data?.offers ?? []), [values.data, offers.data])
  const failed = [values, offers].find((r) => r.isError && !r.data)
  if (failed?.error) return <ErrorState error={failed.error} what="what the device tells" onRetry={() => void failed.refetch()} />

  const run = (d: Decision) => decide.mutate(d, { onError: (e) => toast.push({ kind: 'error', title: 'Could not change that', detail: e.message }) })
  const typed = q.trim().toLowerCase()
  const rows = facts.filter((f) => SHOW[show]?.(f) && (!typed || f.name.toLowerCase().includes(typed)))
  const graphOf = (f: Fact) => drawn?.find((v) => v.device && v.metric === f.metric && v.instance === (f.value?.instance ?? f.offer?.instance))
  const fresh = offers.data?.offers.filter((o) => o.status === 'new') ?? []
  const columns: Column<Fact>[] = [
    { key: 'name', header: 'Value', sortValue: (f) => f.name, render: (f) => <span className="break-words">{f.name}</span> },
    { key: 'now', header: 'Now', sortValue: (f) => f.value?.value ?? f.value?.text, render: (f) => <span className="break-words">{nowText(f.value)}</span> },
    { key: 'range', header: 'Last 24 hours', render: (f) => <span className="text-muted">{rangeText(f.value)}</span> },
    {
      key: 'graph',
      header: 'Graph',
      render: (f) => {
        const v = graphOf(f)
        return v ? (
          <Link to={`/graphs?values=${v.id}&hours=24`} className={LINK} aria-label={`Graph of ${f.name}`}>
            Open
          </Link>
        ) : (
          '—'
        )
      },
    },
    {
      key: 'watched',
      header: 'Watched',
      width: 'w-64',
      sortValue: (f) => f.offer?.status,
      render: (f) => <Watched offer={f.offer} name={f.name} mayEdit={mayEdit} busy={decide.isPending} onDecide={run} onIgnore={(o) => setIgnoring([o])} />,
    },
  ]
  return (
    <div className="flex md:h-[calc(100dvh-14.5rem)] md:min-h-[32rem] flex-col gap-4">
      {offers.data && (fresh.length > 0 || offers.data.gone.length > 0) && (
        <Changes fresh={fresh} gone={offers.data.gone} host={name} mayEdit={mayEdit} busy={decide.isPending} onWatch={() => run({ watch: fresh })} onIgnore={() => setIgnoring(fresh)} />
      )}
      <div className="flex flex-wrap items-end gap-3">
        <div className="w-full sm:w-64">
          <TextInput label="Search" type="search" value={q} onChange={(e) => setQ(e.target.value)} placeholder="Such as fan" />
        </div>
        <Select
          label="Show"
          value={show}
          onChange={(e) => setShow(e.target.value)}
          options={[
            { value: '', label: 'Everything' },
            { value: 'watched', label: 'Watched' },
            { value: 'not', label: 'Not watched' },
            { value: 'ignored', label: 'Ignored' },
            { value: 'gone', label: 'Not there any more' },
          ]}
        />
        <p className="ml-auto pb-2 text-sm text-muted">{rows.length === 1 ? '1 value' : `${rows.length} values`}</p>
      </div>
      <div className="min-h-0 flex-1">
        <Table
          label="All data"
          columns={columns}
          rows={rows}
          groups={groups}
          rowKey={(f) => f.key}
          loading={values.isPending || offers.isPending}
          empty={facts.length === 0 ? <EmptyState title="Nothing read yet">What the device tells shows a few minutes after it was added.</EmptyState> : <EmptyState title="No values match">Clear the search or choose something else to show.</EmptyState>}
        />
      </div>
      {ignoring && <IgnoreDialog offers={ignoring} host={host} onClose={() => setIgnoring(null)} />}
    </div>
  )
}

interface WatchedProps {
  offer: DeviceOffer | undefined
  name: string
  mayEdit: boolean
  busy: boolean
  onDecide: (d: Decision) => void
  onIgnore: (o: DeviceOffer) => void
}

function Watched({ offer: o, name, mayEdit, busy, onDecide, onIgnore }: WatchedProps) {
  if (!o) return <span className="text-muted">—</span>
  if (o.status === 'gone') return <span className="text-muted">Gone{o.gone_at !== null && <> since <Time at={o.gone_at} /></>}</span>
  if (o.status === 'watched' && o.service_id !== null)
    return (
      <Link to={`/services/${o.service_id}`} className={LINK} aria-label={`The check of ${name}`}>
        Yes
      </Link>
    )
  const why = o.ignored && `Ignored by ${o.ignored.by}${o.ignored.reason && `: ${o.ignored.reason}`}`
  return (
    <span className="flex flex-wrap items-center gap-2">
      {why ? <span title={why}>Ignored</span> : o.status === 'new' ? <Chip kind="brand">New</Chip> : <span className="text-muted">No</span>}
      {mayEdit && (
        <Button size="sm" disabled={busy} aria-label={`Watch ${name}`} onClick={() => onDecide({ watch: [o] })}>
          Watch
        </Button>
      )}
      {mayEdit && o.status === 'new' && (
        <Button size="sm" variant="ghost" disabled={busy} aria-label={`Ignore ${name}`} onClick={() => onIgnore(o)}>
          Ignore
        </Button>
      )}
      {mayEdit && why && (
        <Button size="sm" variant="ghost" disabled={busy} aria-label={`Do not ignore ${name}`} onClick={() => onDecide({ restore: [o] })}>
          Undo
        </Button>
      )}
    </span>
  )
}

interface ChangesProps {
  fresh: DeviceOffer[]
  gone: DeviceOffers['gone']
  host: string
  mayEdit: boolean
  busy: boolean
  onWatch: () => void
  onIgnore: () => void
}

/** What the device has more, or less, than when somebody last decided. */
function Changes({ fresh, gone, host, mayEdit, busy, onWatch, onIgnore }: ChangesProps) {
  const [deleting, setDeleting] = useState<DeviceOffers['gone'][number] | null>(null)
  return (
    <Card tight title="Changes on the device">
      <div className="md:max-h-48 space-y-3 overflow-auto text-sm">
        {fresh.length > 0 && (
          <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
            <p className="min-w-0 flex-1 break-words">
              <strong className="font-semibold">New:</strong> {fresh.map((o) => o.name).join(', ')}
            </p>
            {mayEdit && (
              <span className="flex gap-2">
                <Button size="sm" variant="primary" disabled={busy} onClick={onWatch}>
                  {fresh.length > 1 ? 'Watch all' : 'Watch it'}
                </Button>
                <Button size="sm" disabled={busy} onClick={onIgnore}>
                  {fresh.length > 1 ? 'Ignore all' : 'Ignore it'}
                </Button>
              </span>
            )}
          </div>
        )}
        {gone.map((g) => (
          <div key={g.service_id} className="flex flex-wrap items-center gap-x-3 gap-y-2">
            <p className="min-w-0 flex-1 break-words">
              <strong className="font-semibold">Not there any more:</strong>{' '}
              <Link to={`/services/${g.service_id}`} className={LINK}>
                {g.name}
              </Link>
              , since <Time at={g.since} />
            </p>
            {mayEdit && (
              <Button size="sm" onClick={() => setDeleting(g)}>
                Delete check
              </Button>
            )}
          </div>
        ))}
      </div>
      {deleting && <DeleteServiceDialog service={{ id: deleting.service_id, name: deleting.name }} host={host} onClose={() => setDeleting(null)} />}
    </Card>
  )
}

function IgnoreDialog({ offers, host, onClose }: { offers: DeviceOffer[]; host: number; onClose: () => void }) {
  const [reason, setReason] = useState('')
  const decide = useDecide(host)
  const save = () => decide.mutate({ ignore: offers, reason }, { onSuccess: onClose })
  return (
    <Modal
      open
      onClose={onClose}
      title={offers.length === 1 ? `Ignore ${offers[0]?.name}` : `Ignore ${offers.length} new things`}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={decide.isPending} onClick={save}>
            Ignore
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <TextInput label="Why" autoFocus maxLength={500} value={reason} onChange={(e) => setReason(e.target.value)} placeholder="Empty slot" help="So that others know. It can stay empty." />
        <FormError error={decide.error} shown={[]} />
      </div>
    </Modal>
  )
}
