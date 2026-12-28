import { Chip } from '../ui/Chip'
import type { Address, Subnet } from './addresses'

/** What needs a look in a subnet. */
export function SubnetLooks({ of }: { of: Subnet }) {
  return (
    <span className="flex flex-wrap gap-1.5">
      {of.twice > 0 && <Chip kind="crit">✕ {of.twice === 1 ? '1 address used twice' : `${of.twice} addresses used twice`}</Chip>}
      {of.dhcp?.nearly_full && <Chip kind="warn">▲ DHCP nearly full</Chip>}
      {of.dns > 0 && <Chip kind="warn">▲ {of.dns === 1 ? '1 DNS name does not match' : `${of.dns} DNS names do not match`}</Chip>}
    </span>
  )
}

/** And on one address. */
export function AddressLooks({ of }: { of: Address }) {
  return (
    <span className="flex flex-wrap items-center gap-1.5">
      {of.twice && <Chip kind="crit">✕ Used twice</Chip>}
      {of.dns && (
        <span title={`${of.dns.name} leads to ${of.dns.points_to.join(', ')}`}>
          <Chip kind="warn">▲ DNS says {of.dns.points_to[0]}</Chip>
        </span>
      )}
    </span>
  )
}
