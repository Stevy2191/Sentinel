import { Link } from 'react-router'
import { portPath } from '../devices/ports'

const LINK = 'text-brand hover:underline'

/** The switch and port that a host is seen on, as far as they may be seen. */
export function SeenOn({ at }: { at: { switch: { id: number; name: string } | null; port: { id: number; name: string } | null } }) {
  if (!at.switch) return 'A switch you cannot see'
  return (
    <>
      <Link to={`/hosts/${at.switch.id}`} className={LINK}>
        {at.switch.name}
      </Link>
      {at.port && (
        <>
          {' '}
          <Link to={portPath(at.switch.id, at.port.id)} className={LINK}>
            {at.port.name}
          </Link>
        </>
      )}
    </>
  )
}
