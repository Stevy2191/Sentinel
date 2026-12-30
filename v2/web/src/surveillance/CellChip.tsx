import { Link } from 'react-router'
import { TONES } from '../status/states'
import { cx } from '../ui'
import { cellCount, hostsOf, inWords, look, type Cell } from './surveillance'

/** Hosts of one role: how they are, and how many need a look. */
export function CellChip({ cell: c, site }: { cell: Cell; site: number | null }) {
  const { icon, tone } = look(c.state)
  return (
    <Link to={hostsOf(c, site)} aria-label={inWords(c)} title={inWords(c)} className={cx('whitespace-nowrap rounded px-2 py-0.5 text-[13px] font-medium tabular-nums hover:brightness-125', TONES[tone])}>
      <span aria-hidden>{icon}</span> {c.name ?? 'Other'} {cellCount(c)}
    </Link>
  )
}
