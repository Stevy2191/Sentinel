import type { MapView } from './map'

const LEGEND = {
  use: ['Under 70%', '70 to 90%', 'Over 90%, or some down'],
  errors: ['No errors', 'Under 1 per second', '1 per second or more, or some down'],
}

/** What the lines say. */
export function Legend({ color, drawn, shared, standby }: { color: MapView['color']; drawn?: boolean; shared?: boolean; standby?: boolean }) {
  const [ok, warn, crit] = LEGEND[color]
  const items = [
    { name: ok, look: 'stroke-ok' },
    { name: warn, look: 'stroke-warn' },
    { name: crit, look: 'stroke-crit' },
    { name: 'Down', look: 'stroke-crit', dash: '6 4' },
    { name: 'Not known', look: 'stroke-muted' },
    { name: 'Not certain', look: 'stroke-muted', dash: '2 3' },
    ...(standby ? [{ name: 'Standby', look: 'stroke-muted', dash: '6 5', thin: true }] : []),
    ...(shared ? [{ name: 'Shared line', look: 'stroke-muted', wide: true }] : []),
    ...(drawn ? [{ name: 'Drawn by hand', look: 'stroke-brand', dash: '9 3' }] : []),
  ]
  return (
    <ul aria-label="Links" className="flex flex-wrap gap-x-5 gap-y-1 text-xs text-muted">
      {items.map((i) => (
        <li key={i.name} className="flex items-center gap-2">
          <svg aria-hidden width="22" height="4">
            <path d="M0 2H22" strokeWidth={'wide' in i ? 4 : 'thin' in i ? 1.5 : 3} strokeDasharray={'dash' in i ? i.dash : undefined} className={i.look} />
          </svg>
          {i.name}
        </li>
      ))}
    </ul>
  )
}
