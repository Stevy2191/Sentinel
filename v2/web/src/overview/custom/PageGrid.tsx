import type { ReactNode } from 'react'
import { cx } from '../../ui'
import { styleOf, type PageBox } from './boxes'
import { Contents, Total, type ContentsProps } from './Contents'
import { useTitles } from './data'
import { inOrder } from './grid'
import { GRID, PLACE, placeOf, TILE } from './look'

export interface FrameProps {
  title: string
  detail?: ReactNode
  /** At the right of the title. */
  actions?: ReactNode
  /** Before the title. */
  handle?: ReactNode
  /** Nothing inside can be clicked: the page is being changed. */
  still?: boolean
  children: ReactNode
}

/** A box: its title, and what is in it, which scrolls on a computer. */
export function Frame({ title, detail, actions, handle, still, children }: FrameProps) {
  return (
    <>
      <div className="mb-3 flex h-7 shrink-0 items-center gap-2">
        {handle}
        <h2 className="min-w-0 truncate font-semibold">{title}</h2>
        {detail && <span className="min-w-0 shrink-[1000] truncate">{detail}</span>}
        {actions && <div className="ml-auto flex shrink-0 items-center gap-1">{actions}</div>}
      </div>
      <div {...(still && { inert: '' })} className="min-h-0 flex-1 lg:overflow-auto">
        {children}
      </div>
    </>
  )
}

/** The boxes of a page. */
export function PageGrid({ boxes, ...rest }: { boxes: PageBox[] } & Omit<ContentsProps, 'box'>) {
  const titleOf = useTitles()
  return (
    <div className={GRID}>
      {inOrder(boxes).map((b) => {
        const title = titleOf(b)
        return (
          <section key={`${b.x} ${b.y}`} aria-label={title} style={placeOf(b)} className={cx(TILE, PLACE)}>
            <Frame title={title} detail={!styleOf(b)?.total && <Total show={b.show} data={rest.data} />}>
              <Contents box={b} {...rest} />
            </Frame>
          </section>
        )
      })}
    </div>
  )
}
