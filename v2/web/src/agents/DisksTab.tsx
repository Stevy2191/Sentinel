import { useOffers } from '../devices/offers'
import { useDeviceValues } from '../devices/ports'
import { EmptyState } from '../feedback/EmptyState'
import { GraphsTab } from '../graphs/GraphsTab'
import type { GraphValue } from '../graphs/graphs'
import type { ServiceStatus } from '../status/types'
import { DiskTable } from './DiskTable'
import { disksOf } from './disk-health'
import { FlowsCard } from './FlowsCard'
import { HealthCard } from './HealthCard'
import { checkOf, failedText, flowsOf, raidOf, type Server } from './server'
import { StatesCard } from './StatesCard'

const drawn = (v: GraphValue) => ['storage_pct', 'disk_busy_pct', 'disk_read', 'disk_write', 'disk_temperature'].includes(v.metric)

/** How full the disks are, and how hard they work. */
export function DisksTab({ host, server, services }: { host: number; server: Server; services: ServiceStatus[] | undefined }) {
  const offers = useOffers(host).data?.offers ?? []
  const values = useDeviceValues(host).data ?? []
  const [raid, work] = [raidOf(values), flowsOf(values, ['disk_busy_pct', 'disk_read', 'disk_write', 'disk_delay'])]
  const health = disksOf(values)
  if (server.disks.length === 0 && work.length === 0) return <EmptyState title="No disks yet">They show a minute after the agent&rsquo;s first report.</EmptyState>
  return (
    <div className="grid gap-4">
      <DiskTable disks={server.disks} check={(name) => checkOf('storage_pct', name, offers, services ?? [])} />
      <HealthCard {...health} check={(name) => checkOf('disk_health', name, offers, services ?? [])} />
      <StatesCard title="RAID and ZFS pools" detail={failedText(raid)} one="Array" found={raid} check={(name) => checkOf('raid_state', name, offers, services ?? [])} />
      <FlowsCard
        title="Reading and writing"
        one="Disk"
        flows={work}
        columns={[
          ['Busy', 'disk_busy_pct', '%'],
          ['Read', 'disk_read', 'B/s'],
          ['Written', 'disk_write', 'B/s'],
          ['One takes', 'disk_delay', 'ms'],
        ]}
      />
      <GraphsTab host={host} device={false} only={drawn} />
    </div>
  )
}
