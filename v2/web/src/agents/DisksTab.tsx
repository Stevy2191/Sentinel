import { Link } from 'react-router'
import { useOffers } from '../devices/offers'
import { useDeviceValues } from '../devices/ports'
import { EmptyState } from '../feedback/EmptyState'
import { GraphsTab } from '../graphs/GraphsTab'
import type { GraphValue } from '../graphs/graphs'
import { bytes } from '../system/health'
import type { ServiceStatus } from '../status/types'
import { Card, cx } from '../ui'
import { FlowsCard } from './FlowsCard'
import { checkOf, failedText, flowsOf, fullIn, raidOf, type Disk, type Server } from './server'
import { StatesCard } from './StatesCard'

const drawn = (v: GraphValue) => ['storage_pct', 'disk_busy_pct', 'disk_read', 'disk_write'].includes(v.metric)

/** How full the disks are, and how hard they work. */
export function DisksTab({ host, server, services }: { host: number; server: Server; services: ServiceStatus[] | undefined }) {
  const offers = useOffers(host).data?.offers ?? []
  const values = useDeviceValues(host).data ?? []
  const [raid, work] = [raidOf(values), flowsOf(values, ['disk_busy_pct', 'disk_read', 'disk_write', 'disk_delay'])]
  if (server.disks.length === 0 && work.length === 0) return <EmptyState title="No disks yet">They show a minute after the agent&rsquo;s first report.</EmptyState>
  return (
    <div className="grid gap-4">
      <Folders host={host} disks={server.disks} services={services} />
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

const BAR = { warning: 'bg-warn', critical: 'bg-crit' } as Record<string, string>
const TEXT = { warning: 'text-warn', critical: 'text-crit' } as Record<string, string>

/** How full each disk is, and when it is full. The color is that of its check. */
function Folders({ host, disks, services }: { host: number; disks: Disk[]; services: ServiceStatus[] | undefined }) {
  const offers = useOffers(host).data?.offers ?? []
  if (disks.length === 0) return null
  return (
    <Card title="Disks" detail="how full they are">
      <div className="overflow-x-auto">
        <table className="w-full text-sm" aria-label="Disks">
          <thead>
            <tr className="border-b border-line text-left text-xs text-muted">
              <th className="py-1.5 pr-4 font-medium">Disk</th>
              <th className="w-2/5 py-1.5 pr-4 font-medium">Used</th>
              <th className="py-1.5 pr-4 font-medium">Space</th>
              <th className="py-1.5 font-medium">Full in</th>
            </tr>
          </thead>
          <tbody>
            {disks.map((d) => {
              const check = checkOf('storage_pct', d.name, offers, services ?? [])
              const state = check?.state ?? ''
              return (
                <tr key={d.name} className="border-b border-line/60 last:border-0">
                  <th scope="row" className="break-all py-2 pr-4 text-left font-mono text-xs font-normal">
                    {check ? (
                      <Link to={`/services/${check.id}`} className="text-brand hover:underline">
                        {d.name}
                      </Link>
                    ) : (
                      d.name
                    )}
                  </th>
                  <td className="py-2 pr-4">
                    <div className="flex items-center gap-3">
                      <div aria-hidden className="h-2 min-w-12 flex-1 overflow-hidden rounded-full bg-raised">
                        <div className={cx('h-full rounded-full', BAR[state] ?? 'bg-brand')} style={{ width: `${Math.min(100, d.percent)}%` }} />
                      </div>
                      <span className={cx('w-16 whitespace-nowrap text-right tabular-nums', TEXT[state])}>
                        {TEXT[state] && <span aria-hidden>{state === 'critical' ? '✕ ' : '▲ '}</span>}
                        {Math.round(d.percent)}%
                      </span>
                    </div>
                  </td>
                  <td className="whitespace-nowrap py-2 pr-4 text-muted">{d.used_bytes !== null && d.total_bytes !== null ? `${bytes(d.used_bytes)} of ${bytes(d.total_bytes)}` : '—'}</td>
                  <td className={cx('py-2', d.full_in_days !== null && d.full_in_days < 7 ? 'text-warn' : d.full_in_days === null && 'text-muted')}>{fullIn(d)}</td>
                </tr>
              )
            })}
          </tbody>
        </table>
      </div>
    </Card>
  )
}
