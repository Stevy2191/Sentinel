import { useMemo, useState } from 'react'
import { Link, useNavigate, useSearchParams } from 'react-router'
import { fitsSubnet, looks, numberOf, rangeOf, percent, subnetPath, useNeedsLook, useSubnets, type NeedsLook, type Subnet } from '../addresses/addresses'
import { DeviceName } from '../addresses/DeviceName'
import { AddressLooks, SubnetLooks } from '../addresses/Looks'
import { SubnetDialog } from '../addresses/SubnetDialog'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { Where } from '../find/FoundDetail'
import { csvTable } from '../graphs/csv'
import { save as saveFile } from '../graphs/export'
import { SiftedTable, SiftedView } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { useSifted } from '../list/use-sifted'
import { Time } from '../time/Time'
import { Button, cx, type Column } from '../ui'
import { Chip } from '../ui/Chip'

const LINK = 'font-medium text-brand hover:underline'
const VLAN_FROM = { person: undefined, port: 'From the name of the router’s port', switches: 'Switches have its devices in this VLAN' }

const SUBNETS: Column<Subnet>[] = [
  {
    key: 'network',
    header: 'Subnet',
    sortValue: (s) => rangeOf(s.network)[0],
    render: (s) => (
      <Link to={subnetPath(s.network)} className={`${LINK} whitespace-nowrap font-mono text-[13px]`}>
        {s.network}
      </Link>
    ),
  },
  { key: 'name', header: 'Name', sortValue: (s) => s.name.toLowerCase(), render: (s) => <span className="block min-w-32 break-words">{s.name || '—'}{s.hidden && <> <Chip kind="plain">Hidden</Chip></>}</span> },
  { key: 'vlan', header: 'VLAN', phone: 'small', align: 'right', sortValue: (s) => s.vlan, render: (s) => <span title={(s.vlan_from && VLAN_FROM[s.vlan_from]) ?? undefined}>{s.vlan ?? '—'}</span> },
  { key: 'site', header: 'Site', phone: 'small', sortValue: (s) => s.folder?.toLowerCase(), render: (s) => s.folder ?? '—' },
  {
    key: 'share',
    header: 'Used',
    sortValue: (s) => (s.size ? s.used / s.size : 0),
    render: (s) => (
      <span className="flex items-center gap-3">
        <span aria-hidden className="h-2 w-32 overflow-hidden rounded-full bg-raised">
          <span className="block h-full rounded-full bg-brand" style={{ width: `${s.used ? Math.max(3, (s.used / s.size) * 100) : 0}%` }} />
        </span>
        <span className="tabular-nums">{percent(s.used, s.size)}</span>
      </span>
    ),
  },
  { key: 'used', header: 'Addresses', phone: 'small', align: 'right', sortValue: (s) => s.used, render: (s) => <span className="tabular-nums">{s.used.toLocaleString('en-US')}</span> },
  { key: 'free', header: 'Free', phone: 'small', align: 'right', sortValue: (s) => s.size - s.used, render: (s) => <span className="tabular-nums">{(s.size - s.used).toLocaleString('en-US')}</span> },
  { key: 'dhcp', header: 'DHCP range', sortValue: (s) => (s.dhcp ? s.dhcp.used / s.dhcp.size : -1), render: (s) => (s.dhcp ? <span className="whitespace-nowrap tabular-nums">{`${s.dhcp.used} of ${s.dhcp.size}`}</span> : '—') },
  { key: 'look', header: 'Needs a look', sortValue: (s) => -looks(s), render: (s) => <SubnetLooks of={s} /> },
]

const FACETS: Facet<Subnet>[] = [
  { key: 'site', label: 'Site', of: (s) => (s.folder ? { key: s.folder, name: s.folder } : null) },
  { key: 'look', label: 'Needs a look', of: (s) => (looks(s) > 0 ? { key: 'yes', name: 'Yes' } : { key: 'no', name: 'No' }) },
  { key: 'dhcp', label: 'DHCP range', of: (s) => (s.dhcp ? { key: 'yes', name: 'Yes' } : { key: 'no', name: 'No' }) },
]
const NO_ROWS: Subnet[] = []

const LOOK_NAMES = { twice: 'Used twice', dhcp: 'DHCP nearly full', dns: 'DNS does not match' }
const LOOK_FACETS: Facet<NeedsLook>[] = [
  { key: 'what', label: 'What', of: (l) => ({ key: l.kind, name: LOOK_NAMES[l.kind] }) },
  { key: 'subnet', label: 'Subnet', of: (l) => ({ key: l.network, name: l.name || l.network }) },
]
const LOOK_SEARCH = (l: NeedsLook) => [l.network, l.name, l.address?.address, ...(l.address?.devices.flatMap((d) => [d.name, d.mac, d.maker]) ?? [])]

const LOOK: Column<NeedsLook>[] = [
  { key: 'what', header: 'What', sortValue: (l) => LOOK_NAMES[l.kind], render: (l) => (l.address ? <AddressLooks of={{ ...l.address, twice: l.kind === 'twice', dns: l.kind === 'dns' ? l.address.dns : null }} /> : <Chip kind="warn">▲ DHCP nearly full</Chip>) },
  { key: 'address', header: 'Address', sortValue: (l) => numberOf(l.address?.address ?? l.dhcp?.first ?? ''), render: (l) => <span className="whitespace-nowrap font-mono text-[13px]">{l.address?.address ?? (l.dhcp && `${l.dhcp.first} to ${l.dhcp.last}`)}</span> },
  {
    key: 'subnet',
    header: 'Subnet',
    sortValue: (l) => l.name.toLowerCase(),
    render: (l) => (
      <Link to={subnetPath(l.network)} className={LINK}>
        {l.name || l.network}
      </Link>
    ),
  },
  {
    key: 'who',
    header: 'Device',
    sortValue: (l) => l.address?.devices[0]?.name,
    render: (l) => {
      if (l.dhcp) return `${l.dhcp.used} of ${l.dhcp.size} in use`
      const at = l.address
      return at && at.devices.length > 0 ? (
        <span className="block space-y-1.5">
          {at.devices.map((d) => (
            <span key={d.mac ?? d.host?.id} className="block">
              <DeviceName device={d} address={at.address} />
            </span>
          ))}
        </span>
      ) : (
        '—'
      )
    },
  },
  {
    key: 'where',
    header: 'Plugged into',
    sortValue: (l) => l.address?.devices[0]?.place?.on?.name,
    render: (l) => (
      <span className="block space-y-1.5">
        {l.address?.devices.map((d) => (
          <span key={d.mac ?? d.host?.id} className="block">
            {d.place ? <Where place={d.place} /> : '—'}
          </span>
        ))}
      </span>
    ),
  },
  { key: 'seen', header: 'Last seen', sortValue: (l) => l.address?.seen, render: (l) => (l.address?.seen ? <Time at={l.address.seen} style="relative" /> : '—') },
]

const csv = (all: Subnet[]) =>
  csvTable([
    ['Subnet', 'Name', 'VLAN', 'Site', 'Routers', 'Addresses in all', 'Used in 30 days', 'Used in 24 hours', 'Free', 'DHCP first', 'DHCP last', 'DHCP in use', 'Used twice', 'DNS names that do not match'],
    ...all.map((s) => [s.network, s.name, s.vlan, s.folder, s.routers.map((r) => r.host.name).join(' '), s.size, s.used, s.today, s.size - s.used, s.dhcp?.first, s.dhcp?.last, s.dhcp?.used, s.twice, s.dns].map((v) => String(v ?? ''))),
  ])

/** Subnets, and how full they are. */
export function AddressUse() {
  const mayEdit = can(useMe(), 'inventory.edit')
  const navigate = useNavigate()
  const [params, setParams] = useSearchParams()
  const [adding, setAdding] = useState(false)
  const [hidden, setHidden] = useState(false)
  const looking = params.get('show') === 'look'
  const all = useSubnets()
  const look = useNeedsLook(looking)
  const known = useMemo(() => (hidden ? all.data : all.data?.filter((s) => !s.hidden)) ?? NO_ROWS, [all.data, hidden])
  const list = useSifted({ rows: known, columns: SUBNETS, facets: FACETS, fits: fitsSubnet })
  if (all.isError && !all.data) return <ErrorState error={all.error} what="the subnets" onRetry={() => void all.refetch()} full />
  const shown = (all.data ?? []).filter((s) => !s.hidden)
  const hides = (all.data?.length ?? 0) - shown.length
  const count = shown.reduce((n, s) => n + s.twice + s.dns + (s.dhcp?.nearly_full ? 1 : 0), 0)
  const add = mayEdit && (
    <Button variant="primary" onClick={() => setAdding(true)}>
      + Subnet
    </Button>
  )
  const tab = (to: boolean, name: string) => (
    <button type="button" aria-pressed={looking === to} onClick={() => setParams(to ? { show: 'look' } : {}, { replace: true, flushSync: true })} className={cx('h-9 px-4 text-sm', looking === to ? 'bg-nav-active' : 'text-muted hover:text-fg')}>
      {name}
      {to && count > 0 && <> <span className="ml-1 tabular-nums">{count}</span></>}
    </button>
  )
  return (
    <div className="flex min-h-full flex-col gap-4 lg:h-full">
      <PageHeader
        title="Address use"
        actions={
          all.data?.length ? (
            <>
              <div role="group" aria-label="Show" className="flex overflow-hidden rounded-md border border-line">
                {tab(false, 'Subnets')}
                {tab(true, 'Needs a look')}
              </div>
              {!looking && <Button onClick={() => saveFile('subnets.csv', new Blob([csv(list.matching)], { type: 'text/csv;charset=utf-8' }))}>Export</Button>}
              {add}
            </>
          ) : undefined
        }
      />
      {all.data?.length === 0 ? (
        <EmptyState title="No subnets yet" action={add || undefined}>
          They come by themselves once Sentinel reads a router or a firewall over SNMP.
        </EmptyState>
      ) : looking ? (
        look.isError && !look.data ? (
          <ErrorState error={look.error} what="what needs a look" onRetry={() => void look.refetch()} />
        ) : (
          <div className="min-h-80 flex-1">
            <SiftedTable facets={LOOK_FACETS} search={LOOK_SEARCH} placeholder="Address or device" label="Needs a look" columns={LOOK} rows={look.data ?? []} rowKey={(l) => `${l.kind} ${l.address?.address ?? l.network}`} loading={look.isPending} empty="Nothing needs a look." />
          </div>
        )
      ) : (
        <>
          <div className="min-h-80 flex-1">
            <SiftedView label="Subnets" list={list} facets={FACETS} placeholder="Address, name or VLAN" columns={SUBNETS} rows={known} rowKey={(s) => s.network} loading={all.isPending} empty="No subnet fits." />
          </div>
          <div className="flex flex-wrap items-center justify-between gap-3 text-sm text-muted">
            Used: somebody had the address in the last 30 days. DHCP range: in the last 24 hours.
            {hides > 0 && (
              <Button size="sm" variant="ghost" aria-pressed={hidden} onClick={() => setHidden(!hidden)}>
                {hidden ? 'Leave out hidden ones' : `Show ${hides} hidden`}
              </Button>
            )}
          </div>
        </>
      )}
      {adding && (
        <SubnetDialog
          onClose={(network) => {
            setAdding(false)
            if (network) void navigate(subnetPath(network))
          }}
        />
      )}
    </div>
  )
}
