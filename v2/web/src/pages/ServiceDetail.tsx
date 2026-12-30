import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link, useNavigate, useParams } from 'react-router'
import { api } from '../api/client'
import { useCrumb } from '../app/crumb'
import { usePageTitle } from '../app/page-title'
import { can, useMe } from '../auth/session'
import { serviceTarget } from '../downtime/downtime'
import { DowntimeForm } from '../downtime/DowntimeForm'
import { PlannedMark } from '../downtime/PlannedMark'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { useHost, useHostStatus, useProblems, type Host } from '../host/host'
import { OnOffDialog } from '../host/OnOffDialog'
import { OpenProblems, ProblemTable } from '../host/Problems'
import { StateChanges } from '../host/StateChanges'
import { TriggersTab } from '../host/TriggersTab'
import { DependenciesCard } from '../service/DependenciesCard'
import { DeleteServiceDialog } from '../service/DeleteServiceDialog'
import { isAutomatic, isMeasured, kindDef } from '../service/kinds'
import { LimitsCard } from '../service/LimitsCard'
import { RunbookCard } from '../service/RunbookCard'
import { PushUrl } from '../service/PushUrl'
import { useService, useServiceStatus, type Service } from '../service/service'
import { ServiceDialog } from '../service/ServiceDialog'
import { ServiceGraphs } from '../service/ServiceGraphs'
import { UsualCard } from '../service/UsualCard'
import { GroupCard } from '../sites/GroupCard'
import { StateBadge } from '../status/StateBadge'
import { Time } from '../time/Time'
import { Button, Card, Modal, Popover, buttonClass, useToast } from '../ui'

type Dialog = 'downtime' | 'edit' | 'paused' | 'disabled' | 'delete' | 'push'

export function ServiceDetail() {
  const { id = '' } = useParams()
  const service = useService(/^\d+$/.test(id) ? Number(id) : 0)
  const host = useHost(service.data?.host_id ?? 0, !!service.data)
  const outside = useHostStatus(service.data?.host_id ?? 0).data?.outside
  useCrumb(service.data?.name, host.data && { label: host.data.name, to: `/hosts/${host.data.id}` }, outside ? '/outside' : undefined)
  usePageTitle(service.data && host.data ? `${service.data.name} on ${host.data.name}` : 'Service')
  if (service.data && host.data) return <Detail key={service.data.id} service={service.data} host={host.data} />
  const failed = service.isError ? service : host.isError ? host : null
  if (failed)
    return (
      <ErrorState error={failed.error} what="the service" onRetry={() => void failed.refetch()} full>
        <Link to="/services" className={buttonClass()}>
          All services
        </Link>
      </ErrorState>
    )
  return <Loading full />
}

function Detail({ service, host }: { service: Service; host: Host }) {
  const me = useMe()
  const client = useQueryClient()
  const navigate = useNavigate()
  const toast = useToast()
  const [dialog, setDialog] = useState<Dialog | null>(null)
  const status = useServiceStatus(service.id).data
  const problems = useProblems(service.host_id, service.id)
  const mayEdit = can(me, 'inventory.edit')
  const close = () => setDialog(null)
  const check = useMutation({
    mutationFn: () => api('POST', `/hosts/${host.id}/check-now`),
    onSuccess: () => toast.push({ kind: 'success', title: 'Checking now', detail: 'The result shows here in a moment.' }),
    onError: (e) => toast.push({ kind: 'error', title: 'Could not check now', detail: e.message }),
  })
  const on = useMutation({
    mutationFn: () => api('POST', `/services/${service.id}/state`, { state: 'enabled' }),
    onSuccess: () => client.invalidateQueries(),
    onError: (e) => toast.push({ kind: 'error', title: 'Could not turn it on', detail: e.message }),
  })
  const items: Array<{ key: Dialog; label: string }> = [
    ...(service.kind === 'push' ? [{ key: 'push' as const, label: 'New push URL…' }] : []),
    ...(service.state !== 'paused' ? [{ key: 'paused' as const, label: 'Pause…' }] : []),
    ...(service.state !== 'disabled' ? [{ key: 'disabled' as const, label: 'Disable…' }] : []),
    ...(isAutomatic(service) ? [] : [{ key: 'delete' as const, label: 'Delete…' }]),
  ]
  const off = host.state !== 'enabled' ? host : service.state !== 'enabled' ? service : null
  return (
    <div className="grid gap-5">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        {status && <StateBadge of="service" state={status.state} soft={status.soft} />}
        <h1 className="break-all text-2xl font-semibold">{service.name}</h1>
        {status?.in_downtime && <PlannedMark host={host.id} />}
        <p className="text-sm text-muted">
          on{' '}
          <Link to={`/hosts/${host.id}`} className="text-brand hover:underline">
            {host.name}
          </Link>
          {' · '}
          {kindDef(service.kind, service.params)?.name ?? service.kind}
          {status?.since && (
            <>
              {' · like this since '}
              <Time at={status.since} />
            </>
          )}
        </p>
        <div className="ml-auto flex flex-wrap justify-end gap-2">
          {can(me, 'problems.act') && !['push', 'self'].includes(service.kind) && !off && (
            <Button busy={check.isPending} onClick={() => check.mutate()} title="Runs all checks of the host">
              Check now
            </Button>
          )}
          {can(me, 'problems.act') && service.kind !== 'self' && <Button onClick={() => setDialog('downtime')}>Plan downtime</Button>}
          {mayEdit && (
            <>
              {service.state !== 'enabled' && (
                <Button variant="primary" busy={on.isPending} onClick={() => on.mutate()}>
                  Turn on
                </Button>
              )}
              {!isAutomatic(service) && <Button onClick={() => setDialog('edit')}>Edit</Button>}
              <Popover label="More" title="More actions">
                {(shut) => (
                  <ul>
                    {items.map((i) => (
                      <li key={i.key}>
                        <button
                          type="button"
                          className="w-full rounded-md px-3 py-2 text-left text-sm hover:bg-raised"
                          onClick={() => {
                            shut()
                            setDialog(i.key)
                          }}
                        >
                          {i.label}
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
              </Popover>
            </>
          )}
        </div>
      </div>
      {off && (
        <p className="rounded-xl border border-line bg-surface px-5 py-3 text-sm">
          {off === host ? 'Its host is' : 'It is'} <strong className="font-semibold">{off.state}</strong>
          {off.state_note && `: ${off.state_note}`}. Nothing is checked meanwhile.
        </p>
      )}
      {problems.data && <OpenProblems problems={problems.data} />}
      <Card title="Last result" detail={status?.last_check && <>checked <Time at={status.last_check} style="relative" /></>}>
        {/* From the device: always plain text. */}
        <p className="whitespace-pre-wrap break-words font-mono text-sm">{service.status?.output || 'Not checked yet.'}</p>
        {service.kind === 'push' && (
          <p className="mt-2 text-sm text-muted">{service.push?.last_ping ? <>Last report: <Time at={service.push.last_ping} /></> : 'The job has not reported yet.'}</p>
        )}
      </Card>
      {service.kind === 'group' && <GroupCard id={Number(service.params.group)} />}
      <UsualCard service={service} />
      {isMeasured(service) && <ServiceGraphs service={service} />}
      <TriggersTab host={service.host_id} services={[service.name]} only={service.name} />
      <div className="grid items-start gap-5 xl:grid-cols-2">
        <div className="grid min-w-0 gap-5">
          {service.kind !== 'group' && <LimitsCard service={service} />}
          {service.kind !== 'self' && <DependenciesCard service={service} />}
          <RunbookCard service={service} />
        </div>
        <Card title="State changes">
          <StateChanges host={service.host_id} service={service.id} />
        </Card>
      </div>
      <Card title="Problems" detail="open ones first">
        <ProblemTable host={service.host_id} service={service.id} />
      </Card>
      {dialog === 'downtime' && <DowntimeForm targets={[serviceTarget(service.id, host.name, service.name)]} onClose={close} />}
      {dialog === 'edit' && <ServiceDialog host={service.host_id} service={service} onClose={close} />}
      {(dialog === 'paused' || dialog === 'disabled') && <OnOffDialog path={`/services/${service.id}`} name={service.name} to={dialog} onClose={close} />}
      {dialog === 'delete' && <DeleteServiceDialog service={service} host={host.name} onClose={close} onDeleted={() => navigate(`/hosts/${host.id}?tab=services`)} />}
      {dialog === 'push' && <PushDialog service={service} onClose={close} />}
    </div>
  )
}

function PushDialog({ service, onClose }: { service: Service; onClose: () => void }) {
  const client = useQueryClient()
  const make = useMutation({
    mutationFn: () => api<{ path: string }>('POST', `/services/${service.id}/push-token`),
    onSuccess: () => client.invalidateQueries(),
  })
  if (make.data)
    return (
      <Modal open onClose={onClose} title="New push URL" footer={<Button variant="primary" onClick={onClose}>Done</Button>}>
        <PushUrl path={make.data.path} />
      </Modal>
    )
  return (
    <Modal
      open
      onClose={onClose}
      title="Make a new push URL?"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={make.isPending} onClick={() => make.mutate()}>
            Make a new URL
          </Button>
        </>
      }
    >
      <div className="space-y-3 text-sm">
        <p>The old one stops working at once. The job has to use the new one.</p>
        <FormError error={make.error} />
      </div>
    </Modal>
  )
}
