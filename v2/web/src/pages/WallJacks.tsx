import { useState } from 'react'
import { Link } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import { can, canEverywhere, useMe } from '../auth/session'
import { portPath } from '../devices/ports'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { csvTable } from '../graphs/csv'
import { save as saveFile } from '../graphs/export'
import { ImportDialog } from '../jacks/ImportDialog'
import { JackDialog } from '../jacks/JackDialog'
import { useJacks, type Jack } from '../jacks/jacks'
import { SiftedView } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { useSifted } from '../list/use-sifted'
import { Button, type Column } from '../ui'

const LINK = 'font-medium text-brand hover:underline'

const COLUMNS: Column<Jack>[] = [
  { key: 'room', header: 'Room', sortValue: (j) => j.room || null, render: (j) => <span className="break-words">{j.room || '—'}</span> },
  { key: 'jack', header: 'Jack', sortValue: (j) => j.jack || null, render: (j) => <span className="break-words">{j.jack || '—'}</span> },
  {
    key: 'host',
    header: 'Switch',
    sortValue: (j) => j.host.name.toLowerCase(),
    render: (j) => (
      <Link to={`/hosts/${j.host.id}`} className={LINK}>
        {j.host.name}
      </Link>
    ),
  },
  {
    key: 'port',
    header: 'Port',
    sortValue: (j) => j.port.name,
    render: (j) => (
      <Link to={portPath(j.host.id, j.port.id)} className={LINK}>
        {j.port.name}
      </Link>
    ),
  },
]

const FACETS: Facet<Jack>[] = [
  { key: 'switch', label: 'Switch', of: (j) => ({ key: String(j.host.id), name: j.host.name }) },
  { key: 'room', label: 'Room', none: 'No room', of: (j) => (j.room ? { key: j.room, name: j.room } : null) },
]
const SEARCH = (j: Jack) => [j.host.name, j.port.name, j.room, j.jack]
const NO_JACKS: Jack[] = []

/** Which wall jack is patched to which switch port. */
export function WallJacks() {
  const me = useMe()
  const all = useJacks()
  const list = useSifted({ rows: all.data, columns: COLUMNS, facets: FACETS, search: SEARCH })
  const [importing, setImporting] = useState(false)
  const [editing, setEditing] = useState<Jack | null>(null)
  if (all.isError && !all.data) return <ErrorState error={all.error} what="the wall jacks" onRetry={() => void all.refetch()} full />
  const add = canEverywhere(me, 'inventory.edit') && (
    <Button variant="primary" onClick={() => setImporting(true)}>
      Import
    </Button>
  )
  const csv = () => csvTable([['Switch', 'Port', 'Room', 'Jack'], ...list.matching.map((j) => [j.host.name, j.port.name, j.room, j.jack])])
  const edit: Column<Jack> = {
    key: 'edit',
    header: '',
    align: 'right',
    render: (j) => (
      <Button size="sm" aria-label={`Edit the wall jack of ${j.host.name} ${j.port.name}`} onClick={() => setEditing(j)}>
        Edit
      </Button>
    ),
  }
  return (
    <div className="flex min-h-full flex-col gap-4 lg:h-full">
      <PageHeader
        title="Wall jacks"
        actions={
          all.data?.length ? (
            <>
              <Button onClick={() => saveFile('wall-jacks.csv', new Blob([csv()], { type: 'text/csv;charset=utf-8' }))}>Export</Button>
              {add}
            </>
          ) : undefined
        }
      />
      {all.data?.length === 0 ? (
        <EmptyState title="No wall jacks yet" joke="You do not know Jack. Yet." action={add || undefined}>
          Import your patch list (switch, port, room, jack), and Find a device says the room and the jack.
        </EmptyState>
      ) : (
        <div className="min-h-80 flex-1">
          <SiftedView list={list} facets={FACETS} placeholder="Room, jack or switch" label="Wall jacks" columns={can(me, 'inventory.edit') ? [...COLUMNS, edit] : COLUMNS} rows={all.data ?? NO_JACKS} rowKey={(j) => String(j.port.id)} loading={all.isPending} empty="No wall jack fits." />
        </div>
      )}
      {importing && <ImportDialog onClose={() => setImporting(false)} />}
      {editing && <JackDialog port={editing.port.id} at={`${editing.host.name} ${editing.port.name}`} jack={editing} onClose={() => setEditing(null)} />}
    </div>
  )
}
