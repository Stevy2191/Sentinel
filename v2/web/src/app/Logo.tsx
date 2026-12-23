import { cx } from '../ui'

/** The "watchtower eye" with the product name, or alone. Small sizes use the simple drawing, which stays sharp. */
export function Logo({ size = 28, alone = false }: { size?: number; alone?: boolean }) {
  const large = size > 32
  return (
    <span className={cx('flex items-center', large ? 'gap-3' : 'gap-2.5')}>
      <img src={large ? '/logo-large.webp' : '/logo.svg'} width={size} height={size} alt={alone ? 'Sentinel' : ''} />
      {!alone && <span className={cx('font-bold tracking-tight', large ? 'text-2xl' : 'text-lg')}>Sentinel</span>}
    </span>
  )
}
