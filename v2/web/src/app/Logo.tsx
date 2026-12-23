/** The "watchtower eye" with the product name. Small sizes use the simple drawing, which stays sharp. */
export function Logo({ size = 28 }: { size?: number }) {
  const large = size > 32
  return (
    <span className={large ? 'flex items-center gap-3' : 'flex items-center gap-2.5'}>
      <img src={large ? '/logo-large.webp' : '/logo.svg'} width={size} height={size} alt="" />
      <span className={large ? 'text-2xl font-bold tracking-tight' : 'text-lg font-bold tracking-tight'}>Sentinel</span>
    </span>
  )
}
