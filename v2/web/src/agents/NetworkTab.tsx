import { useDeviceValues } from '../devices/ports'
import { EmptyState } from '../feedback/EmptyState'
import { GraphsTab } from '../graphs/GraphsTab'
import type { GraphValue } from '../graphs/graphs'
import { FlowsCard } from './FlowsCard'
import { flowsOf } from './server'

const drawn = (v: GraphValue) => v.metric === 'network_in' || v.metric === 'network_out'

/** What goes through the server's network cards. */
export function NetworkTab({ host }: { host: number }) {
  const cards = flowsOf(useDeviceValues(host).data ?? [], ['network_in', 'network_out', 'network_errors', 'network_dropped'])
  if (cards.length === 0) return <EmptyState title="No network cards yet">They show two minutes after the agent&rsquo;s first report.</EmptyState>
  return (
    <div className="grid gap-4">
      <FlowsCard
        title="Network cards"
        one="Card"
        flows={cards}
        columns={[
          ['In', 'network_in', 'bps'],
          ['Out', 'network_out', 'bps'],
          ['Errors', 'network_errors', '/s'],
          ['Dropped', 'network_dropped', '/s'],
        ]}
      />
      <GraphsTab host={host} device={false} only={drawn} />
    </div>
  )
}
