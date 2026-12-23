/** The "network eye" with the product name. */
export function Logo({ size = 28 }: { size?: number }) {
  return (
    <span className="flex items-center gap-2.5">
      <img src="/logo.svg" width={size} height={size} alt="" />
      <span className="text-lg font-bold tracking-tight">Sentinel</span>
    </span>
  )
}
