import { cx } from '../ui'
import type { DiffLine, Hunk } from './configs'

const NUMBER = 'w-12 select-none whitespace-nowrap px-2 text-right align-top tabular-nums text-muted/80'
const SIGN = { same: ' ', added: '+', removed: '−' }
const ROW = { same: '', added: 'bg-ok/15', removed: 'bg-crit/15' }

function Line({ line }: { line: DiffLine }) {
  return (
    <tr className={ROW[line.kind]}>
      <td className={NUMBER}>{line.old}</td>
      <td className={NUMBER}>{line.new}</td>
      <td className={cx('w-5 select-none text-center align-top font-semibold', line.kind === 'added' && 'text-ok', line.kind === 'removed' && 'text-crit')}>
        {SIGN[line.kind]}
        {line.kind !== 'same' && <span className="sr-only">{line.kind}</span>}
      </td>
      <td className="whitespace-pre-wrap py-px pr-4 [overflow-wrap:anywhere]">
        {line.text}
        {line.secret && line.kind === 'added' && <span className="ml-3 rounded-full bg-raised px-2 font-sans text-xs text-muted">new secret</span>}
      </td>
    </tr>
  )
}

/** What changed between two copies, a few lines around each change. */
export function DiffView({ hunks }: { hunks: Hunk[] }) {
  return (
    <table className="w-full border-collapse font-mono text-[13px] leading-6" aria-label="What changed">
      {hunks.map((h, i) => (
        <tbody key={i} className="border-b border-line last:border-0">
          <tr className="bg-raised/60">
            <th colSpan={4} scope="rowgroup" className="px-3 py-1 text-left font-medium text-muted">
              {h.section ?? 'Top level'}
            </th>
          </tr>
          {h.lines.map((l, n) => (
            <Line key={n} line={l} />
          ))}
        </tbody>
      ))}
    </table>
  )
}

/** A whole configuration with its line numbers. */
export function WholeText({ text, marked }: { text: string; marked: ReadonlySet<number> }) {
  return (
    <table className="w-full border-collapse font-mono text-[13px] leading-6" aria-label="Whole configuration">
      <tbody>
        {text.split('\n').map((line, i) => (
          <tr key={i} className={marked.has(i + 1) ? 'bg-warn/15' : undefined}>
            <td className={NUMBER}>{i + 1}</td>
            <td className="whitespace-pre-wrap py-px pl-2 pr-4 [overflow-wrap:anywhere]">{line}</td>
          </tr>
        ))}
      </tbody>
    </table>
  )
}
