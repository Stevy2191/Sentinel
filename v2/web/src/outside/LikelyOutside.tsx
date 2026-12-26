import { Link } from 'react-router'
import { Chip } from '../ui/Chip'
import { likelyOutside, useOutside } from './outside'

/** On a problem of an outside service whose vendor reports trouble too. */
export function LikelyOutside({ host }: { host: number }) {
  const all = useOutside()
  if (!likelyOutside(all.data).has(host)) return null
  return (
    <>
      {' '}
      <Link to="/outside" title="Its vendor reports trouble too">
        <Chip kind="warn">▲ Likely outside</Chip>
      </Link>
    </>
  )
}
