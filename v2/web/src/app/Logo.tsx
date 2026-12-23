import { cx } from '../ui'

/** The "watchtower eye" with the product name, beside it or under it. Small sizes use the simple drawing, which stays sharp. */
export function Logo({ size = 28, stacked = false }: { size?: number; stacked?: boolean }) {
  const large = size > 32
  return (
    <span className={cx('flex items-center', stacked ? 'flex-col gap-1' : large ? 'gap-3' : 'gap-2.5')}>
      <img src={large ? '/logo-large.webp' : '/logo.svg'} width={size} height={size} alt="" />
      <span className={cx('font-bold tracking-tight', large ? 'text-2xl' : 'text-lg')}>Sentinel</span>
    </span>
  )
}
