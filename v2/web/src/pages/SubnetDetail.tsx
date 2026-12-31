import { useState } from 'react'
import { Link, useNavigate, useParams, useSearchParams } from 'react-router'
import { networkOf, numberOf, useSubnet, type Address, type AddressDevice } from '../addresses/addresses'
import { DeviceName } from '../addresses/DeviceName'
import { Grid } from '../addresses/Grid'
import { AddressLooks } from '../addresses/Looks'
import { SubnetDialog } from '../addresses/SubnetDialog'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { Where } from '../find/FoundDetail'
import { SiftedTable } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { Time } from '../time/Time'
import { Button, type Column } from '../ui'

interface Row {
  at: Address
  device: AddressDevice | null
}

const COLUMNS: Column<Row>[] = [
  { key: 'address', header: 'Address', sortValue: (r) => numberOf(r.at.address), render: (r) => <span className="font-mono text-[13px]">{r.at.address}</span> },
  { key: 'device', header: 'Device', sortValue: (r) => (r.device?.name ?? r.device?.mac)?.toLowerCase(), render: (r) => (r.device ? <DeviceName device={r.device} address={r.at.address} /> : '—') },
  { key: 'where', header: 'Plugged into', sortValue: (r) => r.device?.place?.on?.name, render: (r) => (r.device?.place ? <Where place={r.device.place} /> : '—') },
  { key: 'seen', header: 'Last seen', sortValue: (r) => r.at.seen, render: (r) => (r.at.seen ? <Time at={r.at.seen} style="relative" /> : <span className="text-muted">Does not answer</span>) },
  { key: 'look', header: 'Needs a look', sortValue: (r) => (r.at.twice ? 0 : r.at.dns ? 1 : 2), render: (r) => <AddressLooks of={r.at} /> },
]

const FACETS: Facet<Row>[] = [
  { key: 'look', label: 'Needs a look', of: (r) => (r.at.twice ? { key: 'twice', name: 'Used twice' } : r.at.dns ? { key: 'dns', name: 'DNS does not match' } : { key: 'no', name: 'No' }) },
  { key: 'maker', label: 'Maker', none: 'Not known', of: (r) => (r.device?.maker ? { key: r.device.maker, name: r.device.maker } : null) },
  { key: 'host', label: 'Device', of: (r) => (r.device?.host ? { key: 'yes', name: 'In Sentinel' } : { key: 'no', name: 'Not in Sentinel' }) },
]
const SEARCH = (r: Row) => [r.at.address, r.at.dns?.name, r.device?.name, r.device?.mac, r.device?.maker, r.device?.host?.name]

/** One subnet: every address of it, and who has which. */
export function SubnetDetail() {
  const { subnet: slug = '' } = useParams()
  const network = networkOf(slug)
  const mayEdit = can(useMe(), 'inventory.edit')
  const navigate = useNavigate()
  const [params, setParams] = useSearchParams()
  const [editing, setEditing] = useState(false)
  const chosen = params.get('address')
  const one = useSubnet(network, params.get('part'))
  if (one.isPending) return <Loading />
  if (!one.data) return <ErrorState error={one.error} what="this subnet" onRetry={() => void one.refetch()} full />
  const { subnet, parts, part, addresses } = one.data
  const set = (key: string, value: string | null) => {
    const next = new URLSearchParams(key === 'part' ? {} : params)
    if (value) next.set(key, value)
    else next.delete(key)
    setParams(next, { replace: true })
  }
  const routerAt = (address: string): AddressDevice | null => {
    const host = subnet.routers.find((r) => r.address === address)?.host
    return host ? { mac: null, name: host.name, maker: null, host, place: null } : null
  }
  const rows: Row[] = addresses.filter((a) => !chosen || a.address === chosen).flatMap((at): Row[] => (at.devices.length > 0 ? at.devices.map((device) => ({ at, device })) : [{ at, device: routerAt(at.address) }]))
  return (
    <div className="flex min-h-full flex-col gap-4 lg:h-full">
      <PageHeader
        title={subnet.name || subnet.network}
        detail={
          <span className="flex flex-wrap gap-x-4 gap-y-1">
            {subnet.name && <span className="font-mono text-[13px]">{subnet.network}</span>}
            {subnet.vlan !== null && <span>VLAN {subnet.vlan}</span>}
            {subnet.folder && <span>{subnet.folder}</span>}
            {subnet.routers.map((r) => (
              <span key={r.address}>
                Router{' '}
                <Link to={`/hosts/${r.host.id}`} className="text-brand hover:underline">
                  {r.host.name}
                </Link>
              </span>
            ))}
          </span>
        }
        actions={
          <>
            {parts.length > 1 && (
              <select aria-label="Part of the subnet" value={part} onChange={(e) => set('part', e.target.value)} className="h-9 rounded-md border border-line bg-bg px-3 text-sm">
                {parts.map((p) => (
                  <option key={p.first} value={p.first}>
                    {p.first} ({p.used} used)
                  </option>
                ))}
              </select>
            )}
            {mayEdit && <Button onClick={() => setEditing(true)}>Edit</Button>}
          </>
        }
      />
      <Grid of={one.data} chosen={chosen} onChoose={(a) => set('address', a)} />
      {chosen && (
        <p className="flex items-center gap-3 text-sm">
          Only {chosen}
          <Button size="sm" onClick={() => set('address', null)}>
            Show all
          </Button>
        </p>
      )}
      <div className="min-h-80 flex-1">
        <SiftedTable facets={FACETS} search={SEARCH} placeholder="Address, name or MAC" label="Addresses in use" columns={COLUMNS} rows={rows} rowKey={(r) => `${r.at.address} ${r.device?.mac ?? ''}`} empty="Nobody had an address here in the last 30 days." />
      </div>
      {editing && <SubnetDialog subnet={subnet} onClose={() => setEditing(false)} onGone={() => void navigate('/tools/addresses')} />}
    </div>
  )
}
