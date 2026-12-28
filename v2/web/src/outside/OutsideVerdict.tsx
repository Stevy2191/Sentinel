import { Link } from 'react-router'
import { Chip } from '../ui/Chip'
import { because, useOutside, VERDICTS } from './outside'

/** Beside a problem of an outside service: is it them or us? */
export function OutsideVerdict({ host }: { host: number }) {
  const it = useOutside().data?.find((s) => s.host.id === host)
  if (!it || it.verdict === 'fine' || it.verdict === 'unknown') return null
  const { icon, word, kind } = VERDICTS[it.verdict]
  return (
    <>
      {' '}
      <Link to="/outside" title={because(it) ?? 'Its vendor reports trouble'}>
        <Chip kind={kind}>
          <span aria-hidden>{icon} </span>
          {it.verdict === 'us' ? 'Looks like us' : word}
        </Chip>
      </Link>
    </>
  )
}
