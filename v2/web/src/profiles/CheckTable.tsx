import { STICKY_HEAD } from '../ui'
import { checkName, levelsText, recommendText, type ProfileCheck } from './profiles'

/** What a profile offers, and from when on each is a problem. */
export function CheckTable({ checks }: { checks: ProfileCheck[] }) {
  return (
    <table className="w-full text-sm" aria-label="What it offers">
      <thead className={STICKY_HEAD}>
        <tr>
          {['Offers', 'Recommended', 'Warning / critical'].map((h) => (
            <th key={h} className="py-2 pr-4 font-medium">
              {h}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {checks.map((c) => (
          <tr key={c.id} className="border-b border-line/60 last:border-0">
            <td className="break-words py-2 pr-4" title={c.reads.join(', ') || undefined}>
              {checkName(c)}
            </td>
            <td className="py-2 pr-4 text-muted">{recommendText(c)}</td>
            <td className="py-2 pr-4 tabular-nums">{levelsText(c)}</td>
          </tr>
        ))}
      </tbody>
    </table>
  )
}
