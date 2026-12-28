import { Link } from 'react-router'
import { Chip } from '../ui/Chip'

/** Beside a state: it is in planned downtime, so nobody has to run. */
export function PlannedMark({ host }: { host: number }) {
  return (
    <Link to={`/downtimes?host_id=${host}`} title="In planned downtime. Show it" className="hover:brightness-125">
      <Chip kind="brand">Planned</Chip>
    </Link>
  )
}
