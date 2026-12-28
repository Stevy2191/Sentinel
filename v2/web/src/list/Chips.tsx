import { Popover, cx } from '../ui'

interface ChipItem {
  key: string
  text: string
  /** Where it comes from, in words. */
  from?: string
  /** Set on this very row, not taken from elsewhere. */
  own: boolean
}

/** So many are shown; the others are behind "+2". */
const FEW = 2

const look = (own: boolean) => cx('truncate rounded-full border px-2 py-0.5 text-xs', own ? 'border-transparent bg-raised' : 'border-line text-muted')

/** Tags or labels of a row, on one line. */
export function Chips({ items, what, of }: { items: ChipItem[]; what: string; of: string }) {
  if (items.length === 0) return <>—</>
  const more = items.length - FEW
  return (
    <span className="flex items-center gap-1 whitespace-nowrap">
      {items.slice(0, FEW).map((t) => (
        <span key={t.key} title={[t.text, t.from].filter(Boolean).join(', ')} className={cx(look(t.own), 'max-w-40')}>
          {t.text}
        </span>
      ))}
      {more > 0 && (
        <Popover label={`+${more}`} title={`All ${what} of ${of}`} chip>
          {() => (
            <ul className="grid gap-1.5 text-sm">
              {items.map((t) => (
                <li key={t.key} className="flex items-baseline gap-3 whitespace-nowrap">
                  <span className={look(t.own)}>{t.text}</span>
                  {t.from && <span className="ml-auto text-xs text-muted">{t.from}</span>}
                </li>
              ))}
            </ul>
          )}
        </Popover>
      )}
    </span>
  )
}
