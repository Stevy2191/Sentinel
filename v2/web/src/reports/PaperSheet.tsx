import type { CSSProperties, ReactNode } from 'react'
import { cx } from '../ui'
import { EditText } from './EditText'
import { PaperBlock } from './PaperBlock'
import type { Paper, PaperSection } from './types'

const triplet = (hex: string) => (/^#[0-9a-f]{6}$/i.test(hex) ? [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)).join(' ') : undefined)

interface PaperSheetProps {
  paper: Paper
  /** Where the logo is, when it is on. */
  logo?: string | null
  /** The part being worked on. */
  chosen?: string | null
  /** Draws a part's contents instead: words that can be typed. */
  body?: (s: PaperSection) => ReactNode | undefined
  onChoose?: (id: string) => void
  /** The line under the title and who made it can be typed over. */
  onAround?: (key: '/subtitle' | '/by', text: string) => void
}

/** The report as it prints: a white sheet in both themes. */
export function PaperSheet({ paper: p, logo, chosen, body, onChoose, onAround }: PaperSheetProps) {
  return (
    <article aria-label={p.title} className="paper mx-auto max-w-[53rem] rounded-sm bg-paper px-5 py-7 text-sm text-paper-ink shadow-xl sm:px-14 sm:py-12" style={{ '--paper-accent': triplet(p.look.color) } as CSSProperties}>
      {(logo || p.look.organization) && (
        <div className="mb-3 flex items-center gap-3 font-medium">
          {logo && <img src={logo} alt="" className="h-9" />}
          {p.look.organization}
        </div>
      )}
      <div className="mb-4 h-[3px] bg-paper-accent" />
      <h2 className="break-words text-3xl font-semibold">{p.title}</h2>
      {onAround ? <EditText label="What it is about" value={p.subtitle} onSave={(t) => onAround('/subtitle', t)} className="-mx-1 mt-1 text-base text-paper-quiet" /> : <p className="mt-1.5 text-base text-paper-quiet">{p.subtitle}</p>}
      <div className="mt-2 flex flex-wrap items-baseline gap-x-5 gap-y-1 text-xs">
        {p.about.map((a) => (
          <span key={a.label}>
            <span className="text-paper-quiet">{a.label}</span> {onAround && a.label === 'Prepared by' ? <EditText label={a.label} value={a.value} onSave={(t) => onAround('/by', t)} className="!inline-grid" /> : a.value}
          </span>
        ))}
      </div>
      <div className="mt-6 space-y-6">
        {p.sections.map((s) => (
          // Choosing a part here only points it out in the list beside it, which has buttons for the keyboard.
          <section key={s.id} id={`part-${s.id}`} aria-label={s.title || undefined} onClick={onChoose && (() => onChoose(s.id))} className={cx('scroll-mt-4 rounded-sm', chosen === s.id && 'outline outline-2 outline-offset-8 outline-paper-accent/50')}>
            {s.title && <h3 className="mb-2 text-base font-semibold">{s.title}</h3>}
            {body?.(s) ?? (
              <div className="space-y-3">
                {s.blocks.map((b, n) => (
                  <PaperBlock key={n} block={b} />
                ))}
              </div>
            )}
          </section>
        ))}
      </div>
      {p.look.footer && <p className="mt-8 border-t border-paper-hair pt-2 text-xs text-paper-quiet">{p.look.footer}</p>}
    </article>
  )
}
