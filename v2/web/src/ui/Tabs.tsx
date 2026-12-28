import { useEffect, useId, useRef, type KeyboardEvent, type ReactNode } from 'react'
import { cx } from './cx'

export interface TabItem<K extends string> {
  key: K
  label: string
  /** Small count shown after the label, e.g. open problems. */
  count?: number
  /** So many are in trouble; shown instead of the count. */
  bad?: number
  /** None of those is critical. */
  mild?: boolean
}

export interface TabsProps<K extends string> {
  items: TabItem<K>[]
  value: K
  onChange: (key: K) => void
  /** Rendered as the panel for the selected tab. */
  children: ReactNode
  label: string
  /** The panel takes the rest of the page's height. */
  fill?: boolean
}

/** Tabs with ARIA roles and arrow-key, Home and End navigation. */
export function Tabs<K extends string>({ items, value, onChange, children, label, fill }: TabsProps<K>) {
  const base = useId()
  const refs = useRef<Array<HTMLButtonElement | null>>([])

  // Where they don't all fit, the open one is in view.
  const row = useRef<HTMLDivElement>(null)
  const count = items.length
  useEffect(() => {
    const el = row.current
    const tab = el?.querySelector<HTMLElement>('[aria-selected=true]')
    if (!el || !tab || el.scrollWidth <= el.clientWidth) return
    const [box, at] = [el.getBoundingClientRect(), tab.getBoundingClientRect()]
    if (at.left < box.left || at.right > box.right) el.scrollLeft += at.left - box.left - (box.width - at.width) / 2
  }, [value, count])

  const onKey = (e: KeyboardEvent, i: number) => {
    const last = items.length - 1
    const next =
      e.key === 'ArrowRight' ? (i === last ? 0 : i + 1)
      : e.key === 'ArrowLeft' ? (i === 0 ? last : i - 1)
      : e.key === 'Home' ? 0
      : e.key === 'End' ? last
      : null
    if (next === null) return
    e.preventDefault()
    const item = items[next]
    if (!item) return
    onChange(item.key)
    refs.current[next]?.focus()
  }

  return (
    <div className={cx(fill && 'flex min-h-0 flex-1 flex-col')}>
      <div ref={row} role="tablist" aria-label={label} className="flex gap-1 overflow-x-auto border-b border-line">
        {items.map((t, i) => {
          const selected = t.key === value
          return (
            <button
              key={t.key}
              ref={(el) => {
                refs.current[i] = el
              }}
              // Not "submit": tabs can stand in a form.
              type="button"
              role="tab"
              id={`${base}-tab-${t.key}`}
              aria-selected={selected}
              aria-controls={`${base}-panel`}
              tabIndex={selected ? 0 : -1}
              onClick={() => onChange(t.key)}
              onKeyDown={(e) => onKey(e, i)}
              className={cx(
                // Holds the text for screen readers, which would widen a phone's page.
                'relative whitespace-nowrap border-b-2 px-4 py-2 text-sm font-medium transition-colors',
                selected ? 'border-brand text-fg' : 'border-transparent text-muted hover:text-fg',
              )}
            >
              {t.label}
              {!!t.bad && (
                <>
                  {' '}
                  <span className={cx('ml-1 tabular-nums', t.mild ? 'text-warn' : 'text-crit')}>
                    <span aria-hidden>{t.mild ? '▲' : '✕'} </span>
                    {t.bad}
                    <span className="sr-only"> in trouble</span>
                  </span>
                </>
              )}
              {!t.bad && t.count !== undefined && (
                <span className="ml-2 rounded-full bg-raised px-2 py-0.5 text-xs text-muted">{t.count}</span>
              )}
            </button>
          )
        })}
      </div>
      <div role="tabpanel" id={`${base}-panel`} aria-labelledby={`${base}-tab-${value}`} className={cx('pt-4', fill && 'min-h-72 flex-1')}>
        {children}
      </div>
    </div>
  )
}
