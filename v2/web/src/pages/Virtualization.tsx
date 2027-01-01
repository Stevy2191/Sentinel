import { Link, useSearchParams } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { Tabs, buttonClass } from '../ui'
import { ClusterCard } from '../virt/ClusterCard'
import { Machines } from '../virt/Machines'
import { standing, useClusters, useMachines } from '../virt/virt'

const ADD = '/config/hosts/new?what=hypervisor'

/** Hypervisors: clusters with their nodes and storage, and all machines. */
export function Virtualization() {
  const [params, setParams] = useSearchParams()
  const mayEdit = can(useMe(), 'inventory.edit')
  const clusters = useClusters()
  const machines = useMachines()
  const tab = params.get('tab') === 'machines' ? 'machines' : 'clusters'
  const add = mayEdit && (
    <Link to={ADD} className={buttonClass()}>
      Add a hypervisor
    </Link>
  )
  if (clusters.isError && !clusters.data) return <ErrorState error={clusters.error} what="the hypervisors" onRetry={() => void clusters.refetch()} full />
  if (!clusters.data) return <Loading full />
  if (clusters.data.length === 0)
    return (
      <div className="grid gap-4">
        <PageHeader title="Virtualization" />
        <EmptyState title="No hypervisors yet" action={add}>
          Connect Proxmox to see its nodes, machines, storage and backups here.
        </EmptyState>
      </div>
    )
  const undecided = machines.data?.filter((m) => ['new', 'same'].includes(standing(m))).length
  return (
    <div className="flex flex-col gap-4 md:h-full md:min-h-[32rem]">
      <PageHeader title="Virtualization" actions={add} />
      <div className="min-h-0 flex-1">
        <Tabs
          label="Virtualization"
          fill
          value={tab}
          onChange={(t) => setParams(t === 'clusters' ? {} : { tab: t }, { replace: true })}
          items={[
            { key: 'clusters', label: clusters.data.every((c) => c.single) ? 'Nodes' : 'Clusters', count: clusters.data.length },
            { key: 'machines', label: 'Machines', count: machines.data?.length },
          ]}
        >
          {tab === 'clusters' ? (
            <div className="grid content-start gap-4 md:h-full md:overflow-y-auto">
              {!!undecided && mayEdit && (
                <p className="rounded-lg light-edge bg-surface px-5 py-3 text-sm">
                  {undecided} {undecided === 1 ? 'machine is' : 'machines are'} not in Sentinel yet.{' '}
                  <Link to="?tab=machines" className="text-brand hover:underline">
                    Choose which to add
                  </Link>
                </p>
              )}
              {clusters.data.map((c) => (
                <ClusterCard key={c.id} cluster={c} />
              ))}
            </div>
          ) : (
            <Machines machines={machines.data} loading={machines.isPending} />
          )}
        </Tabs>
      </div>
    </div>
  )
}
