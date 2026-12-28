import { Chip } from '../ui/Chip'
import type { Downtime } from './downtime'

const LABELS = { active: 'Active', upcoming: 'Upcoming', ended: 'Over', canceled: 'Canceled' }

export function StateChip({ state }: { state: Downtime['state'] }) {
  return <Chip kind={state === 'active' ? 'brand' : 'plain'}>{LABELS[state]}</Chip>
}
