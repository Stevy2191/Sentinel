import { isTroubled, portState, type Port } from '../devices/ports'
import { cx } from '../ui'
import { PortButton } from './PortButton'
import type { Block, Place, Unit } from './layout'

const LOOK = {
  up: 'border-ok/40 bg-ok/15 text-ok',
  warn: 'border-warn/60 bg-warn/20 text-warn',
  down: 'border-line bg-raised text-muted',
  off: 'border-dashed border-line text-muted line-through',
}
const lookOf = (p: Port) => (isTroubled(p) ? 'warn' : portState(p) === 'up' ? 'up' : portState(p) === 'off' ? 'off' : 'down')

/** The ports with their numbers, as they sit on the device. */
export function SimplePanel({ unit, dark, onOpen }: { unit: Unit; dark: boolean; onOpen: (p: Port) => void }) {
  return (
    <div className="flex flex-wrap items-center gap-x-5 gap-y-3">
      {unit.blocks.map((b, i) => (
        <PortBlock key={i} block={b} dark={dark} onOpen={onOpen} />
      ))}
    </div>
  )
}

function PortBlock({ block, dark, onOpen }: { block: Block; dark: boolean; onOpen: (p: Port) => void }) {
  const cell = (p: Place | undefined, row: number) =>
    p ? (
      <PortButton
        key={p.port.id}
        port={p.port}
        onOpen={onOpen}
        className={cx(
          'flex h-7 min-w-8 items-center justify-center whitespace-nowrap border px-1 text-xs font-medium tabular-nums hover:brightness-125',
          block.sfp ? 'rounded-sm border-x-4' : 'rounded-md',
          LOOK[dark ? 'down' : lookOf(p.port)],
        )}
      >
        {p.text}
      </PortButton>
    ) : (
      <span key={`empty-${row}`} />
    )
  return (
    <div className="min-w-0">
      {block.label && <p className="mb-1 text-xs text-muted">{block.label}</p>}
      <div className="flex flex-wrap gap-1.5">
        {block.top.map((p, i) => (
          <div key={p.port.id} className="grid gap-1.5">
            {cell(p, 0)}
            {block.rows === 2 && cell(block.bottom[i], 1)}
          </div>
        ))}
      </div>
    </div>
  )
}

/** What the colors mean; the shape or a word says it too. */
export function PanelLegend() {
  const items: Array<[keyof typeof LOOK, string]> = [
    ['up', 'Up'],
    ['warn', 'Errors or nearly full'],
    ['down', 'Down'],
    ['off', 'Turned off'],
  ]
  return (
    <ul className="mt-4 flex flex-wrap gap-x-5 gap-y-1 text-xs text-muted">
      {items.map(([look, text]) => (
        <li key={look} className="flex items-center gap-1.5">
          <span aria-hidden className={cx('h-3 w-4 rounded-sm border', LOOK[look])} />
          {text}
        </li>
      ))}
    </ul>
  )
}
