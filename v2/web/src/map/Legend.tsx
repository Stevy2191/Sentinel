import type { MapView } from './map'

const LEGEND = {
  use: ['Under 70%', '70 to 90%', 'Over 90%, or some down'],
  errors: ['No errors', 'Under 1 per second', '1 per second or more, or some down'],
}

/** What the lines and boxes say. */
export function Legend({ color, drawn, reached, standby, hypervisors, traffic }: { color: MapView['color']; drawn?: boolean; reached?: boolean; standby?: boolean; hypervisors?: boolean; traffic?: boolean }) {
  const [ok, warn, crit] = LEGEND[color]
  const items = [
    { name: ok, look: 'stroke-ok' },
    { name: warn, look: 'stroke-warn' },
    { name: crit, look: 'stroke-crit' },
    { name: 'Down', look: 'stroke-crit', dash: '6 4' },
    { name: 'Not known', look: 'stroke-muted' },
    { name: 'Not certain', look: 'stroke-muted', dash: '2 3' },
    ...(reached ? [{ name: 'Reached through, link not seen', look: 'stroke-muted', dash: '10 4 2 4', middle: true }] : []),
    ...(standby ? [{ name: 'Standby', look: 'stroke-muted', dash: '6 5', thin: true }] : []),
    ...(traffic ? [{ name: 'Traffic: more, faster dots for more', look: 'stroke-ok', dash: '2 1 2 4 2 7', wide: true }] : []),
    ...(drawn ? [{ name: 'Drawn by hand', look: 'stroke-brand', dash: '9 3' }] : []),
  ]
  return (
    <ul aria-label="Links" className="flex flex-wrap gap-x-5 gap-y-1 text-xs text-muted">
      {items.map((i) => (
        <li key={i.name} className="flex items-center gap-2">
          <svg aria-hidden width={'middle' in i ? 32 : 22} height="4">
            <path d={'middle' in i ? 'M0 2H32' : 'M0 2H22'} strokeWidth={'wide' in i ? 4 : 'thin' in i ? 1.5 : 'middle' in i ? 2 : 3} strokeDasharray={'dash' in i ? i.dash : undefined} className={i.look} />
          </svg>
          {i.name}
        </li>
      ))}
      {hypervisors && (
        <li className="flex items-center gap-2">
          <svg aria-hidden width="22" height="14" className="fill-none stroke-muted">
            <rect x="0.6" y="0.6" width="20.8" height="12.8" rx="3" strokeWidth={1.2} />
            <rect x="3.2" y="3.2" width="15.6" height="7.6" rx="1.5" strokeWidth={1.2} />
          </svg>
          Hypervisor
        </li>
      )}
    </ul>
  )
}
