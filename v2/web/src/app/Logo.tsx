import { EyeLogo } from './EyeLogo'

/** The "watchtower eye" with the product name. It moves only where `alive` says so. */
export function Logo({ large = false, alive = false, onPoke }: { large?: boolean; alive?: boolean; onPoke?: () => boolean }) {
  return large ? (
    <span className="flex items-center gap-3">
      <img src="/logo-large.webp" width={72} height={72} alt="" />
      <span className="text-2xl font-bold tracking-tight">Sentinel</span>
    </span>
  ) : (
    <span className="flex items-center gap-2.5">
      <EyeLogo alive={alive} onPoke={onPoke} />
      <span className="text-lg font-bold tracking-tight">Sentinel</span>
    </span>
  )
}
