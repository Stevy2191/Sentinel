import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { SiftedTable } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { AddOutside } from '../outside/AddOutside'
import { DayStrip } from '../outside/DayStrip'
import { EditOutside } from '../outside/EditOutside'
import { VERDICTS, badgeState, because, byVerdict, plain, timeText, useOutside, worstOf, type OutsideService, type OwnCheck } from '../outside/outside'
import { StateBadge } from '../status/StateBadge'
import { Time } from '../time/Time'
import { Button, buttonClass, type Column } from '../ui'
import { Chip } from '../ui/Chip'
import { copyText } from '../ui/copy'
import { ActionDialog } from '../problems/ActionDialog'
import { SeverityBadge } from '../status/SeverityBadge'
import { Lasted } from '../time/Lasted'
import { useToast } from '../ui/toast-context'

const RANK = ['critical', 'warning', 'unknown', 'pending', 'ok']
const LINK = 'text-brand hover:underline'
const iso = (s: number) => new Date(s * 1000).toISOString()

function CheckLine({ check: c }: { check: OwnCheck }) {
  const name = c.name || 'Host check'
  const time = timeText(c)
  return (
    <span className="block break-words text-xs text-muted">
      {c.service_id === null ? name : <Link to={`/services/${c.service_id}`} className={LINK}>{name}</Link>}
      {time && <span className="tabular-nums"> {time}</span>}
    </span>
  )
}

function Ours({ of: s }: { of: OutsideService }) {
  const worst = worstOf(s.ours)
  if (!worst) return <span className="text-muted">No checks</span>
  const state = badgeState(worst.state)
  return (
    <div className="min-w-44 space-y-1">
      <StateBadge of="service" state={state} soft={state !== 'ok' && worst.state_type === 'soft'} />
      {state !== 'ok' && worst.output && <span className="line-clamp-2 break-words text-sm">{plain(worst.output)}</span>}
      {s.ours.slice(0, 4).map((c) => (
        <CheckLine key={c.service_id ?? 0} check={c} />
      ))}
      {s.ours.length > 4 && <span className="block text-xs text-muted">and {s.ours.length - 4} more</span>}
    </div>
  )
}

/** Its open problems, and who has them. */
function Open({ of: s, acknowledge }: { of: OutsideService; acknowledge?: (ids: number[]) => void }) {
  const worst = s.open[0]
  if (!worst) return <span className="text-muted">—</span>
  const free = s.open.filter((p) => p.by === null).map((p) => p.id)
  const taken = s.open.find((p) => p.by !== null)?.by
  return (
    <div className="min-w-28 space-y-1.5">
      <SeverityBadge severity={worst.severity} />
      <Link to={s.open.length === 1 ? `/problems/${worst.id}` : `/problems?host_id=${s.host.id}`} className={`block text-sm ${LINK}`}>
        {s.open.length > 1 && <span className="block">{s.open.length} problems,</span>}for <Lasted from={iso(worst.opened)} />
      </Link>
      {free.length === 0 ? (
        <Chip kind="ok">✓ {taken}</Chip>
      ) : (
        acknowledge && (
          <Button size="sm" aria-label={`Acknowledge ${s.host.name}`} onClick={() => acknowledge(free)}>
            Acknowledge
          </Button>
        )
      )}
    </div>
  )
}

function columns(edit?: (s: OutsideService) => void, acknowledge?: (ids: number[]) => void): Column<OutsideService>[] {
  return [
    {
      key: 'name',
      header: 'Service',
      sortValue: (s) => s.host.name.toLowerCase(),
      render: (s) => (
        <div className="min-w-32">
          <Link to={`/hosts/${s.host.id}`} className={`break-words font-medium ${LINK}`}>
            {s.host.name}
          </Link>
          {s.affects && <span className="mt-0.5 block break-words text-xs text-muted">{s.affects}</span>}
          {s.state !== 'enabled' && (
            <span className="mt-1 block">
              <Chip kind="plain">{s.state === 'paused' ? 'Paused' : 'Disabled'}</Chip>
            </span>
          )}
        </div>
      ),
    },
    {
      key: 'theirs',
      header: 'What they say',
      sortValue: (s) => (s.theirs ? RANK.indexOf(badgeState(s.theirs.state)) : null),
      render: (s) => (
        <div className="min-w-44 space-y-1">
          {s.theirs ? (
            <>
              <StateBadge of="service" state={badgeState(s.theirs.state)} />
              {s.theirs.state !== 'OK' && <span className="line-clamp-3 break-words text-sm">{plain(s.theirs.says)}</span>}
            </>
          ) : (
            <span className="text-muted">No open status feed</span>
          )}
          {s.page && (
            <a href={s.page} target="_blank" rel="noopener noreferrer" className={`block text-xs ${LINK}`}>
              Their status page
            </a>
          )}
        </div>
      ),
    },
    { key: 'ours', header: 'Our own checks', sortValue: (s) => { const w = worstOf(s.ours); return w ? RANK.indexOf(badgeState(w.state)) : null }, render: (s) => <Ours of={s} /> },
    {
      key: 'verdict',
      header: 'Them or us?',
      sortValue: (s) => VERDICTS[s.verdict].rank,
      render: (s) => {
        const v = VERDICTS[s.verdict]
        const why = because(s)
        return (
          <div className="min-w-28">
            <Chip kind={v.kind}>
              <span aria-hidden>{v.icon} </span>
              {v.word}
            </Chip>
            {why && <span className="mt-1 block text-xs text-muted">{why}</span>}
            {s.since !== null && s.verdict !== 'fine' && (
              <span className="mt-1 block text-xs text-muted">
                Since <Time at={iso(s.since)} />
              </span>
            )}
          </div>
        )
      },
    },
    { key: 'open', header: 'Problem', sortValue: (s) => s.open[0]?.opened, render: (s) => <Open of={s} acknowledge={acknowledge} /> },
    { key: 'day', header: '24 h', width: 'w-32', render: (s) => <DayStrip name={s.host.name} day={s.day} /> },
    {
      key: 'actions',
      header: '',
      align: 'right',
      render: (s) => (
        <span className="whitespace-nowrap">
          <Link to={`/outside/${s.host.id}/route`} aria-label={`View route to ${s.host.name}`} className={buttonClass('ghost', 'sm')}>
            View route
          </Link>
          {edit && (
            <Button size="sm" variant="ghost" aria-label={`Edit ${s.host.name}`} onClick={() => edit(s)}>
              Edit
            </Button>
          )}
        </span>
      ),
    },
  ]
}

const FACETS: Facet<OutsideService>[] = [
  { key: 'verdict', label: 'Them or us?', of: (s) => ({ key: s.verdict, name: VERDICTS[s.verdict].word }) },
  { key: 'problem', label: 'Problem', of: (s) => (s.open.length === 0 ? { key: 'none', name: 'None' } : s.open.some((p) => p.by === null) ? { key: 'open', name: 'Not acknowledged' } : { key: 'taken', name: 'Acknowledged' }) },
  { key: 'state', label: 'Checking', of: (s) => ({ key: s.state, name: { enabled: 'On', paused: 'Paused', disabled: 'Disabled' }[s.state] }) },
]
const SEARCH = (s: OutsideService) => [s.host.name, s.affects]

function Them({ of: s }: { of: OutsideService }) {
  const toast = useToast()
  const copy = async () => {
    const done = await copyText(`${s.host.name} is having issues on its side. We are watching it.`)
    toast.push(done ? { kind: 'success', title: 'Copied' } : { kind: 'error', title: 'Could not copy it' })
  }
  return (
    <section aria-label={`${s.host.name}: it’s them`} className="space-y-2 rounded-lg border border-warn/50 bg-warn/10 px-4 py-3">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <Chip kind="warn">▲ Outside problem</Chip>
        <strong className="min-w-0 break-words">{s.host.name}: it’s them, not us.</strong>
        <span className="ml-auto text-sm text-muted">
          {s.since !== null && (
            <>
              Since <Time at={iso(s.since)} />
            </>
          )}
          {s.problems > 0 && (
            <>
              {' · '}
              <Link to={`/problems?host_id=${s.host.id}`} className={LINK}>
                {s.problems === 1 ? '1 problem' : `${s.problems} problems`}
              </Link>
            </>
          )}
        </span>
      </div>
      <p className="break-words text-sm">{plain(s.theirs?.says ?? null)} Our own checks fail too.</p>
      <div className="flex flex-wrap gap-2">
        {s.page && (
          <a href={s.page} target="_blank" rel="noopener noreferrer" className={buttonClass('secondary', 'sm')}>
            Open their status page
          </a>
        )}
        <Button size="sm" onClick={() => void copy()}>
          Copy a line for the help desk
        </Button>
      </div>
    </section>
  )
}

function Us({ all }: { all: OutsideService[] }) {
  if (all.length === 0) return null
  return (
    <section aria-label="It looks like us" className="rounded-lg border border-crit/50 bg-crit/10 px-4 py-3">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <Chip kind="crit">✕ Our side</Chip>
        <strong>It looks like us, not them.</strong>
      </div>
      <p className="mt-2 break-words text-sm">
        {all.map((s) => s.host.name).join(', ')} cannot be reached from here, and their vendors report nothing. Look at the internet line, the firewall and DNS first.
      </p>
    </section>
  )
}

/** Is it them or us? */
export function OutsideServices() {
  const me = useMe()
  const toast = useToast()
  const list = useOutside()
  const [adding, setAdding] = useState(false)
  const [taking, setTaking] = useState<number[] | null>(null)
  const [editing, setEditing] = useState<OutsideService | null>(null)
  const check = useMutation({
    mutationFn: () => api<{ queued: number }>('POST', '/outside/check-now'),
    onSuccess: ({ queued }) => toast.push({ kind: 'success', title: queued === 1 ? '1 check is running' : `${queued} checks are running` }),
    onError: (e) => toast.push({ kind: 'error', title: 'Could not check now', detail: e.message }),
  })
  const mayEdit = can(me, 'inventory.edit')
  if (list.isError && !list.data) return <ErrorState error={list.error} what="the outside services" onRetry={() => void list.refetch()} full />
  const rows = byVerdict(list.data ?? [])
  const none = list.data?.length === 0
  const add = mayEdit && (
    <Button variant="primary" onClick={() => setAdding(true)}>
      + Service
    </Button>
  )
  return (
    <div className="flex min-h-full flex-col gap-4 lg:h-full">
      <PageHeader
        title="Outside services"
        detail="Is it them or us?"
        actions={
          !none && (
            <>
              {can(me, 'problems.act') && (
                <Button busy={check.isPending} onClick={() => check.mutate()}>
                  Check all now
                </Button>
              )}
              {add}
            </>
          )
        }
      />
      {none ? (
        <EmptyState title="No outside services yet" action={add || undefined}>
          Add the cloud services you depend on. When one fails, Sentinel shows whether it is them or you.
        </EmptyState>
      ) : (
        <>
          <Us all={rows.filter((s) => s.verdict === 'us')} />
          {rows
            .filter((s) => s.verdict === 'them')
            .map((s) => (
              <Them key={s.host.id} of={s} />
            ))}
          <div className="min-h-80 flex-1">
            <SiftedTable label="Outside services" facets={FACETS} search={SEARCH} placeholder="Service" columns={columns(mayEdit ? setEditing : undefined, can(me, 'problems.act') ? setTaking : undefined)} rows={rows} rowKey={(s) => String(s.host.id)} loading={list.isPending} />
          </div>
        </>
      )}
      {adding && <AddOutside onClose={() => setAdding(false)} />}
      {taking && <ActionDialog action="acknowledge" ids={taking} onClose={() => setTaking(null)} onDone={() => setTaking(null)} />}
      {editing && <EditOutside service={editing} onClose={() => setEditing(null)} />}
    </div>
  )
}
