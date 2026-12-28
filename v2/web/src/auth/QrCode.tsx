import { useMemo } from 'react'
import { encode } from 'uqr'

/** A QR code drawn here, so its content (a secret) never leaves the page.
 * Always dark on white: many scanners can't read the reverse. */
export function QrCode({ value, label }: { value: string; label: string }) {
  const { size, path } = useMemo(() => {
    const qr = encode(value, { ecc: 'M', border: 2 })
    const path = qr.data.flatMap((row, y) => row.map((dark, x) => (dark ? `M${x} ${y}h1v1h-1z` : ''))).join('')
    return { size: qr.size, path }
  }, [value])
  return (
    <svg viewBox={`0 0 ${size} ${size}`} role="img" aria-label={label} shapeRendering="crispEdges" className="h-48 w-48 rounded-lg bg-white">
      <path d={path} className="fill-black" />
    </svg>
  )
}
