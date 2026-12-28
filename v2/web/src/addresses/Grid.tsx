import { cx } from '../ui'
import { cellsOf, type Cell, type SubnetDetails } from './addresses'

const LOOK = {
  twice: 'border-crit bg-crit/20 font-semibold text-crit',
  today: 'border-primary bg-primary text-on-primary',
  quiet: 'border-primary/40 bg-primary/25',
  free: 'border-line text-muted',
}

function lookOf(c: Cell): keyof typeof LOOK {
  if (!c.found) return 'free'
  return c.found.twice ? 'twice' : c.found.today ? 'today' : 'quiet'
}

const SAYS = { twice: 'used by two devices', today: 'in use today', quiet: 'not seen today', free: 'free' }

/** Every address of a part of a subnet, as a square. A click shows only that
 * one in the table below, which says the same in words. */
export function Grid({ of, chosen, onChoose }: { of: SubnetDetails; chosen: string | null; onChoose: (address: string | null) => void }) {
  const cells = cellsOf(of.subnet.network, of.part, of.addresses)
  const n = (look: keyof typeof LOOK) => cells.filter((c) => !c.none && lookOf(c) === look).length
  const { dhcp } = of.subnet
  return (
    <section aria-label="Addresses" className="rounded-xl border border-line bg-surface p-4">
      <div className="grid grid-cols-8 gap-1 sm:grid-cols-[repeat(16,minmax(0,1fr))] xl:grid-cols-[repeat(32,minmax(0,1fr))]">
        {cells.map((c) => {
          if (c.none) return <span key={c.address} aria-hidden className="grid h-7 place-items-center text-xs text-muted/50">{c.label}</span>
          const look = lookOf(c)
          const box = cx('grid h-7 w-full place-items-center rounded border text-xs tabular-nums', LOOK[look], c.address === chosen && 'outline outline-2 outline-offset-1 outline-fg')
          const title = [c.address, ...(c.found?.devices.map((d) => d.name ?? d.mac ?? '') ?? []), SAYS[look]].join(' · ')
          return c.found ? (
            <button key={c.address} type="button" tabIndex={-1} title={title} aria-label={title} aria-pressed={c.address === chosen} className={box} onClick={() => onChoose(c.address === chosen ? null : c.address)}>
              {look === 'twice' ? `✕${c.label}` : c.label}
            </button>
          ) : (
            <span key={c.address} title={title} className={box}>
              {c.label}
            </span>
          )
        })}
      </div>
      <div className="mt-3 flex flex-wrap gap-x-5 gap-y-1 text-sm text-muted">
        <Key look="today">{n('today')} in use today</Key>
        <Key look="quiet">{n('quiet')} not seen today</Key>
        <Key look="free">{n('free')} free</Key>
        {n('twice') > 0 && <Key look="twice">{n('twice')} used by two devices</Key>}
        {dhcp && (
          <span className="sm:ml-auto">
            DHCP hands out {dhcp.first} to {dhcp.last}: {dhcp.used} of {dhcp.size} in use
          </span>
        )}
      </div>
    </section>
  )
}

const Key = ({ look, children }: { look: keyof typeof LOOK; children: React.ReactNode }) => (
  <span className="inline-flex items-center gap-2">
    <span aria-hidden className={cx('grid h-3.5 w-5 place-items-center rounded-sm border text-[9px] leading-none', LOOK[look])}>
      {look === 'twice' && '✕'}
    </span>
    {children}
  </span>
)
