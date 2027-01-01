import { useRef, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link, useParams } from 'react-router'
import { api } from '../api/client'
import { useCrumb } from '../app/crumb'
import { useKeys } from '../app/keys'
import { usePageTitle } from '../app/page-title'
import { can, canEverywhere, useMe } from '../auth/session'
import { problemTargets } from '../downtime/downtime'
import { DowntimeForm } from '../downtime/DowntimeForm'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { hostCheckText, useHost, useHostServices, type Host } from '../host/host'
import { QuickActions } from '../host/QuickActions'
import type { Trigger } from '../host/triggers'
import { LIVE } from '../live/live'
import { OutsideVerdict } from '../outside/OutsideVerdict'
import { ActionDialog } from '../problems/ActionDialog'
import { alertLines, useProblemAlerts } from '../problems/alerts'
import { useEvents } from '../problems/events'
import { Facts } from '../problems/Facts'
import { helpPath } from '../help/data'
import type { ServiceRunbook } from '../help/own'
import { HostName } from '../problems/HostName'
import { MovedServers } from '../problems/MovedServers'
import { OtherProblems } from '../problems/OtherProblems'
import { fullTitle, graphHours, movedTitle, type Problem, type ProblemAction } from '../problems/problems'
import { Symptoms } from '../problems/Symptoms'
import { Timeline } from '../problems/Timeline'
import { isMeasured, kindDef, paramText } from '../service/kinds'
import { useService, type Service } from '../service/service'
import { CheckGraphs } from '../service/ServiceGraphs'
import { UsualCard } from '../service/UsualCard'
import { GroupCard } from '../sites/GroupCard'
import { SeverityBadge } from '../status/SeverityBadge'
import { Cause, MakeReport } from '../reports/Cause'
import { ticketText, useTicketState } from '../tickets/desk'
import { Lasted } from '../time/Lasted'
import { Time } from '../time/Time'
import { Button, Card, buttonClass } from '../ui'
import { Chip } from '../ui/Chip'

export function ProblemDetail() {
  const { id = '' } = useParams()
  const known = /^\d+$/.test(id) ? Number(id) : 0
  const problem = useQuery({ queryKey: ['problems', 'one', known], queryFn: ({ signal }) => api<Problem>('GET', `/problems/${known}`, undefined, signal), meta: LIVE })
  const title = problem.data && fullTitle(problem.data, problem.data.host.name)
  useCrumb(title)
  usePageTitle(title ?? 'Problem')
  if (problem.data) return <Detail key={problem.data.id} problem={problem.data} title={title ?? ''} />
  if (problem.isError)
    return (
      <ErrorState error={problem.error} what="the problem" onRetry={() => void problem.refetch()} full>
        <Link to="/problems" className={buttonClass()}>
          All problems
        </Link>
      </ErrorState>
    )
  return <Loading full />
}

function Detail({ problem: p, title }: { problem: Problem; title: string }) {
  const mayAct = can(useMe(), 'problems.act')
  const [action, setAction] = useState<ProblemAction | 'downtime' | null>(null)
  // Where a graph starts; it must not jump while the page is open.
  const [hours] = useState(() => graphHours(p.opened_at, Date.now()))
  const comment = useRef<HTMLInputElement>(null)
  const host = useHost(p.host.id, !p.host_deleted).data
  const services = useHostServices(p.host.id).data?.items
  const service = useService(p.service_id ?? 0, p.service_id !== null).data
  const open = !p.closed_at
  // About several servers: the one that carries it says nothing by itself.
  const moved = movedTitle(p) !== null
  const ticket = useTicketState(p.id).data
  useKeys(
    mayAct
      ? {
          a: open && !p.acknowledged ? () => setAction('acknowledge') : undefined,
          c: () => comment.current?.focus(),
          d: open ? () => setAction('downtime') : undefined,
        }
      : {},
  )
  const trouble = { from: Date.parse(p.opened_at) / 1000, to: p.closed_at ? Date.parse(p.closed_at) / 1000 : undefined }
  return (
    <div className="grid gap-5">
      <div className="flex flex-wrap items-center gap-3">
        <SeverityBadge severity={p.severity} />
        {!open && <Chip kind="ok">✓ Over</Chip>}
        {open && <OutsideVerdict host={p.host.id} />}
        {p.needs_fix && <Chip kind="warn">Needs a fix note</Chip>}
        <h1 className="min-w-0 break-words text-2xl font-semibold">{title}</h1>
      </div>
      {mayAct && (
        <div className="-mt-1 flex flex-wrap gap-2">
          {open &&
            (p.acknowledged ? (
              <Button onClick={() => setAction('unacknowledge')}>Take back acknowledgement</Button>
            ) : (
              <Button variant="primary" onClick={() => setAction('acknowledge')}>
                Acknowledge
              </Button>
            ))}
          <Button onClick={() => comment.current?.focus()}>Comment</Button>
          {open && (
            <>
              <Button onClick={() => setAction('severity')}>Change severity</Button>
              {p.suppressed_until ? <Button onClick={() => setAction('unsuppress')}>Stop suppressing</Button> : <Button onClick={() => setAction('suppress')}>Suppress</Button>}
            </>
          )}
          {ticket?.can_open && <Button onClick={() => setAction('open_ticket')}>Open ticket</Button>}
          <Button onClick={() => setAction('ticket')}>{p.ticket ? 'Edit ticket' : 'Link existing ticket'}</Button>
          {open && <Button onClick={() => setAction('downtime')}>Plan downtime</Button>}
          <MakeReport problem={p.id} />
          {open && p.manual_close && <Button onClick={() => setAction('close')}>Close</Button>}
        </div>
      )}
      <div className="grid items-start gap-5 lg:grid-cols-3">
        <div className="grid min-w-0 gap-5 lg:col-span-2">
          {moved ? <MovedServers problem={p.id} over={!open} /> : <WhatHappened problem={p} host={host} service={service} />}
          {p.service_id !== null && service?.kind === 'group' && <GroupCard id={Number(service.params.group)} />}
          {p.service_id !== null && service && <UsualCard service={service} />}
        </div>
        <Status problem={p} />
      </div>
      {host && services && !moved && <QuickActions host={host} services={services} />}
      {hours !== null && p.service_id !== null && service && isMeasured(service) && <CheckGraphs of={`services/${service.id}`} service={service} start={hours} trouble={trouble} />}
      {hours !== null && p.service === '' && host && !['none', 'self'].includes(host.check_mode) && <CheckGraphs of={`hosts/${host.id}`} start={hours} trouble={trouble} />}
      <div className="grid items-start gap-5 lg:grid-cols-2">
        <Timeline problem={p.id} comment={mayAct ? comment : undefined} />
        <div className="grid min-w-0 gap-5">
          {p.symptoms + p.hosts_cut_off > 0 && <Symptoms problem={p.id} />}
          {!moved && <OtherProblems problem={p} />}
        </div>
      </div>
      {action === 'downtime' && <DowntimeForm targets={problemTargets([p])} onClose={() => setAction(null)} />}
      {action && action !== 'downtime' && <ActionDialog action={action} ids={[p.id]} problem={p} name={title} onClose={() => setAction(null)} />}
    </div>
  )
}

/** When a service's check calls it a warning or critical. */
function limitText(service: Service): string {
  return (kindDef(service.kind, service.params)?.fields ?? [])
    .filter((f) => f.limit && (service.params[f.key] ?? f.standard) !== undefined)
    .map((f) => `${f.label} ${paramText(f, service.params).text}`)
    .join(' · ')
}

function WhatHappened({ problem: p, host, service }: { problem: Problem; host: Host | undefined; service: Service | undefined }) {
  const triggers = useQuery({
    queryKey: ['host', p.host.id, 'triggers'],
    queryFn: ({ signal }) => api<Trigger[]>('GET', `/hosts/${p.host.id}/triggers`, undefined, signal),
    enabled: p.trigger !== '' && !p.host_deleted,
    meta: LIVE,
  })
  const runbook = useQuery({ queryKey: ['problem', p.id, 'runbook'], queryFn: ({ signal }) => api<ServiceRunbook>('GET', `/problems/${p.id}/runbook`, undefined, signal) }).data?.runbook
  const trigger = triggers.data?.find((t) => t.id === p.trigger_id)
  const address = host && [host.address, host.dns_name].filter((a) => a && a !== host.name).join(' · ')
  return (
    <Card title="What happened">
      <Facts
        rows={[
          [
            'Host',
            <>
              <HostName of={p} />
              {address && ` (${address})`}
              {p.site && ` at ${p.site.name}`}
            </>,
          ],
          [
            'Service',
            p.service &&
              (p.service_id ? (
                <Link to={`/services/${p.service_id}`} className="text-brand hover:underline">
                  {p.service}
                </Link>
              ) : (
                `${p.service} (removed since)`
              )),
          ],
          // From the device: always plain text.
          [p.trigger ? 'Values' : 'Check output', p.output && <span className="whitespace-pre-wrap font-mono text-xs">{p.output}</span>],
          ['Trigger', p.trigger && (trigger ? <code className="font-mono text-xs">{trigger.expression}</code> : triggers.isPending ? '…' : `${p.trigger} (removed since)`)],
          ['Host check', !p.service && !p.trigger && host && hostCheckText(host)],
          ['Limits', !p.trigger && service && limitText(service)],
          [
            'Runbook',
            runbook && (
              <Link to={helpPath(runbook.slug)} className="text-brand hover:underline">
                {runbook.title}
              </Link>
            ),
          ],
          [
            'Links',
            host && host.links.length > 0 && (
              <span className="flex flex-wrap gap-x-4 gap-y-1">
                {host.links.map((l) => (
                  <a key={l.url + l.title} href={l.url} target="_blank" rel="noopener noreferrer" className="text-brand hover:underline">
                    {l.title} <span aria-hidden>↗</span>
                  </a>
                ))}
              </span>
            ),
          ],
          // Made safe by the server.
          ['Notes', host?.notes_html && <div className="help-text md:max-h-48 overflow-y-auto text-sm" dangerouslySetInnerHTML={{ __html: host.notes_html }} />],
        ]}
      />
    </Card>
  )
}

function Status({ problem: p }: { problem: Problem }) {
  const events = useEvents(p.id).data
  const desk = useTicketState(p.id).data?.ticket
  const alerts = useProblemAlerts(p.id).data
  const mayLog = canEverywhere(useMe(), 'settings.manage')
  const said = p.acknowledged && events?.filter((e) => e.kind === 'acknowledged').at(-1)?.text
  return (
    <Card title="Status">
      <Facts
        rows={[
          ['Started', <Time at={p.opened_at} />],
          ['Cause', <Cause problem={p} />],
          ['Ended', p.closed_at && <Time at={p.closed_at} />],
          ['Why it ended', p.closed_at && [p.closed_by && `Closed by ${p.closed_by}`, p.close_note].filter(Boolean).join(': ')],
          [p.closed_at ? 'Lasted' : 'Going on for', <Lasted from={p.opened_at} to={p.closed_at} />],
          [
            'Acknowledged',
            p.acknowledged ? (
              <>
                <Chip kind="ok">✓ {p.acknowledged.by}</Chip> <Time at={p.acknowledged.at} />
                {said && <span className="block whitespace-pre-wrap break-words text-muted">{said}</span>}
                {!p.acknowledged.sticky && !p.closed_at && <span className="block text-muted">Until its state changes</span>}
              </>
            ) : (
              <span className="text-muted">{p.closed_at ? 'No' : 'Not yet'}</span>
            ),
          ],
          [
            'Next alert',
            !p.closed_at &&
              alerts &&
              alertLines(alerts, p).map((l) => (
                <span key={l.text} className="block">
                  {l.text}
                  {l.next && (
                    <>
                      , <Time at={l.next} />
                    </>
                  )}
                </span>
              )),
          ],
          [
            'Messages',
            mayLog && (
              <Link to={`/alerting/log?problem_id=${p.id}`} className="text-brand hover:underline">
                Delivery log
              </Link>
            ),
          ],
          [
            'Caused by',
            p.root && (
              <Link to={`/problems/${p.root.id}`} className="text-brand hover:underline">
                a problem on {p.root.host.name}
              </Link>
            ),
          ],
          ['In downtime until', p.downtime && <Time at={p.downtime.until} />],
          ['Suppressed until', p.suppressed_until && <Time at={p.suppressed_until} />],
          ['Severity', p.check_severity && <>Set by hand; the check says <SeverityBadge severity={p.check_severity} /></>],
          [
            'Ticket',
            p.ticket ? (
              <>
                {p.ticket.url ? (
                  <a href={p.ticket.url} target="_blank" rel="noopener noreferrer" className="text-brand hover:underline">
                    {p.ticket.number} <span aria-hidden>↗</span>
                  </a>
                ) : (
                  p.ticket.number
                )}
                {desk && ` · ${ticketText(desk)}`}
                {desk?.waits_for_fix && <span className="block text-muted">Waits for a comment with “This fixed it”</span>}
              </>
            ) : (
              desk?.state === 'new' && 'Being opened…'
            ),
          ],
          ['Times fired', p.times_fired],
          ['Last 7 days', p.fired_7d > 1 && `Happened ${p.fired_7d} times`],
        ]}
      />
    </Card>
  )
}
