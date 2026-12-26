import { Link } from 'react-router'
import type { AddressDevice } from './addresses'

/** The device that has an address, with a way to more about it. */
export function DeviceName({ device, address }: { device: AddressDevice; address: string }) {
  const to = device.mac ? `/tools/find?${new URLSearchParams({ q: address, mac: device.mac })}` : `/hosts/${device.host?.id}`
  const more = [device.name && device.mac, device.maker].filter(Boolean).join(' · ')
  return (
    <>
      <Link to={to} className="break-words font-medium text-brand hover:underline">
        {device.name ?? device.mac}
      </Link>
      {more && <span className="block text-xs text-muted">{more}</span>}
    </>
  )
}
