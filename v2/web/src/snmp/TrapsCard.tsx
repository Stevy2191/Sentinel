import { Card } from '../ui'
import { useMibModule } from './mibs'

/** The messages a device can send by itself. */
export function TrapsCard({ module }: { module: string }) {
  const traps = useMibModule(module).data?.traps ?? []
  if (traps.length === 0) return null
  return (
    <Card tight title="Traps in this MIB" detail={String(traps.length)} className="flex min-h-0 flex-col xl:w-80">
      <ul className="md:max-h-80 min-h-0 flex-1 space-y-2.5 overflow-y-auto text-sm xl:max-h-none">
        {traps.map((t) => (
          <li key={t.oid} title={t.description} className="[overflow-wrap:anywhere]">
            {t.name}
            <span className="line-clamp-2 text-muted">{t.description}</span>
          </li>
        ))}
      </ul>
    </Card>
  )
}
