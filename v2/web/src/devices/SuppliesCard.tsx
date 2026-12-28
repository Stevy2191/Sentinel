import { Card, cx } from '../ui'
import { useDeviceValues } from './ports'
import { suppliesOf } from './values'

/** What is left in a printer, the least first. */
export function SuppliesCard({ host }: { host: number }) {
  const supplies = suppliesOf(useDeviceValues(host).data ?? [])
  if (supplies.length === 0) return null
  return (
    <Card tight title="Supplies" detail="what is left">
      <dl className="grid md:max-h-80 grid-cols-[auto_minmax(3rem,1fr)_auto] items-center gap-x-4 gap-y-2 overflow-y-auto text-sm">
        {supplies.map((s) => (
          <div key={s.name} className="contents">
            <dt className="min-w-0 break-words">{s.name}</dt>
            <dd aria-hidden className="h-1.5 overflow-hidden rounded-full bg-raised">
              {s.left !== null && <span className={cx('block h-full rounded-full', s.left <= 10 ? 'bg-warn' : 'bg-brand')} style={{ width: `${s.left}%` }} />}
            </dd>
            <dd className="text-right tabular-nums">{s.left === null ? s.word : `${Math.round(s.left)}%`}</dd>
          </div>
        ))}
      </dl>
    </Card>
  )
}
