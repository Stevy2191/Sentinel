import { Link } from 'react-router'
import { Facts } from '../problems/Facts'
import { Time } from '../time/Time'
import { Card, ScrollBox } from '../ui'
import { SeenOn } from './SeenOn'
import { moves, unclearText, useWhereabouts, worthSaying } from './whereabouts'

/** At which site a host runs, once there is something to say about it. */
export function WhereCard({ host }: { host: number }) {
  const where = useWhereabouts(host).data
  if (!where || !worthSaying(where)) return null
  const { now, home } = where
  const moved = moves(where)
  return (
    <Card
      tight
      title="Where it runs"
      actions={
        <Link to="/help/running-at-another-site" className="text-brand hover:underline">
          Help
        </Link>
      }
    >
      <Facts
        rows={[
          [
            where.cannot_tell ? 'Last known' : 'Now',
            now && (
              <>
                <span className="font-medium">{now.site.name}</span>, since <Time at={now.since} />
              </>
            ),
          ],
          ['Usually', now && home && home.id !== now.site.id && home.name],
          [
            'Seen on',
            now && (
              <>
                <SeenOn at={now} />, <Time at={now.seen} style="relative" />
              </>
            ),
          ],
          ['Not clear now', where.cannot_tell && unclearText(where.cannot_tell)],
        ]}
      />
      {where.always_there && now && (
        <p className="mt-3 text-sm text-muted">
          Always seen at {now.site.name}. If it belongs there, move it to that folder.
        </p>
      )}
      {moved.length > 0 && (
        <>
          <h3 className="mb-1 mt-4 text-sm text-muted">Moves</h3>
          <ScrollBox label="Moves">
            <ul className="space-y-1.5 text-sm">
              {moved.map((m) => (
                <li key={m.at} className="flex flex-wrap justify-between gap-x-3">
                  <span className="min-w-0 break-words">
                    {m.from} <span aria-hidden>→</span>
                    <span className="sr-only">to</span> {m.to}
                  </span>
                  <span className="text-muted">
                    <Time at={m.at} />
                  </span>
                </li>
              ))}
            </ul>
          </ScrollBox>
        </>
      )}
    </Card>
  )
}
