import { Link } from 'react-router'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { SeenOn } from '../host/SeenOn'
import { useMoved, type Moved } from '../host/whereabouts'
import { StateBadge } from '../status/StateBadge'
import { Time } from '../time/Time'
import { Card, Table, type Column } from '../ui'
import { Facts } from './Facts'

type Row = Moved['hosts'][number] & { at: string }

const COLUMNS: Column<Row>[] = [
  {
    key: 'host',
    header: 'Server',
    sortValue: (r) => r.host.name,
    render: (r) => (
      <Link to={`/hosts/${r.host.id}`} className="font-medium text-brand hover:underline">
        {r.host.name}
      </Link>
    ),
  },
  { key: 'at', header: 'Running at', sortValue: (r) => r.at },
  { key: 'on', header: 'Seen on', render: (r) => (r.until === null ? <SeenOn at={r} /> : '—') },
  { key: 'since', header: 'Since', sortValue: (r) => r.until ?? r.since, render: (r) => <Time at={r.until ?? r.since} /> },
  { key: 'state', header: 'State now', phone: 'mark', render: (r) => <StateBadge of="host" state={r.state} /> },
]

/** What a problem about servers at another site says, and which they are. */
export function MovedServers({ problem, over }: { problem: number; over: boolean }) {
  const moved = useMoved(problem)
  if (!moved.data) return moved.isError ? <ErrorState error={moved.error} what="the servers" onRetry={() => void moved.refetch()} /> : <Loading />
  const home = moved.data.home?.name ?? 'a site that was deleted'
  const site = moved.data.site?.name ?? 'a site that was deleted'
  const { hosts } = moved.data
  const away = hosts.filter((h) => h.until === null)
  const first = Math.min(...hosts.map((h) => h.since))
  return (
    <>
      <Card title="What happened">
        <Facts
          rows={[
            ['Belong to', home],
            [
              over ? 'Ran at' : 'Run at',
              <>
                <span className="font-medium">{site}</span>
                {hosts.length > 0 && (
                  <>
                    , since <Time at={first} />
                  </>
                )}
              </>,
            ],
            ['How we know', `Switches at ${site} ${over ? 'had' : 'have'} them on their ports, and those at ${home} no longer ${over ? 'did' : 'do'}.`],
            ['Ends', !over && `When the last one is back at ${home}`],
          ]}
        />
      </Card>
      {hosts.length > 0 && (
        <Card title="Servers that moved" detail={!over && away.length < hosts.length ? `${hosts.length - away.length} of ${hosts.length} are back` : undefined}>
          <div className="md:max-h-96 md:overflow-y-auto">
            <Table label="Servers that moved" columns={COLUMNS} rows={hosts.map((h) => ({ ...h, at: h.until === null ? site : home }))} rowKey={(r) => String(r.host.id)} />
          </div>
        </Card>
      )}
    </>
  )
}
