import type { ReactNode } from 'react'
import { StateBadge } from '../status/StateBadge'
import { Button, Checkbox } from '../ui'
import { ANSWERS, groupOffers, offerKey, recommended, type Offer } from './devices'

interface OfferListProps {
  offers: Offer[]
  /** Keys of the chosen ones. */
  chosen: ReadonlySet<string>
  onChange: (chosen: Set<string>) => void
}

/** What a device can be watched for, with how each is now. */
export function OfferList({ offers, chosen, onChange }: OfferListProps) {
  const set = (keys: string[], on: boolean) => {
    const next = new Set(chosen)
    for (const k of keys) {
      if (on) next.add(k)
      else next.delete(k)
    }
    onChange(next)
  }
  return (
    <div className="space-y-4">
      <div className="flex flex-wrap gap-2">
        <Button size="sm" onClick={() => onChange(new Set(offers.map((o) => offerKey(o.params))))}>
          Check all
        </Button>
        <Button size="sm" onClick={() => onChange(new Set([...recommended(offers)]))}>
          Recommended only
        </Button>
      </div>
      {groupOffers(offers).map((g) => {
        const keys = g.offers.map((o) => offerKey(o.params))
        const on = keys.filter((k) => chosen.has(k)).length
        const list = (
          <ul aria-label={g.title} className="space-y-1.5">
            {g.offers.map((o, n) => {
              const key = keys[n] ?? ''
              return (
                <li key={key} className="flex items-start gap-3">
                  {/* Every other check needs that one. */}
                  <Checkbox className="min-w-0 flex-1" label={o.name} help={o.now} checked={chosen.has(key)} disabled={key === ANSWERS} onChange={(e) => set([key], e.target.checked)} />
                  {o.state !== 'ok' && <StateBadge of="service" state={o.state} />}
                </li>
              )
            })}
          </ul>
        )
        if (!g.fold) return <Titled key={g.title} title={g.title}>{list}</Titled>
        return (
          <details key={g.title} className="rounded-lg border border-line px-4 py-3">
            <summary className="cursor-pointer text-sm font-medium">
              {g.title} <span className="font-normal text-muted">{`${on} of ${keys.length} chosen`}</span>
            </summary>
            <div className="mt-3 md:max-h-72 space-y-3 overflow-y-auto">
              <Checkbox label={`All ${keys.length}`} checked={on === keys.length} onChange={(e) => set(keys, e.target.checked)} />
              {list}
            </div>
          </details>
        )
      })}
    </div>
  )
}

function Titled({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div>
      <h3 className="mb-2 text-xs font-semibold text-muted">{title}</h3>
      {children}
    </div>
  )
}
