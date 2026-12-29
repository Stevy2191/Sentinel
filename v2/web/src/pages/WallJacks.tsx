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
import { fitting, useJacks, type Jack } from '../jacks/jacks'
import { Button, Table, type Column } from '../ui'

const LINK = 'font-medium text-brand hover:underline'

const COLUMNS: Column<Jack>[] = [
  { key: 'room', header: 'Room', sortValue: (j) => j.room.toLowerCase(), render: (j) => <span className="break-words">{j.room || '—'}</span> },
  { key: 'jack', header: 'Jack', sortValue: (j) => j.jack.toLowerCase(), render: (j) => <span className="break-words">{j.jack || '—'}</span> },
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
    render: (j) => (
      <Link to={portPath(j.host.id, j.port.id)} className={LINK}>
        {j.port.name}
      </Link>
    ),
  },
]

/** Which wall jack is patched to which switch port. */
export function WallJacks() {
  const me = useMe()
  const all = useJacks()
  const [text, setText] = useState('')
  const [importing, setImporting] = useState(false)
  const [editing, setEditing] = useState<Jack | null>(null)
  if (all.isError && !all.data) return <ErrorState error={all.error} what="the wall jacks" onRetry={() => void all.refetch()} full />
  const rows = fitting(all.data ?? [], text)
  const add = canEverywhere(me, 'inventory.edit') && (
    <Button variant="primary" onClick={() => setImporting(true)}>
      Import
    </Button>
  )
  const csv = () => csvTable([['Switch', 'Port', 'Room', 'Jack'], ...rows.map((j) => [j.host.name, j.port.name, j.room, j.jack])])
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
              <input type="search" aria-label="Find a wall jack" placeholder="Room, jack or switch" value={text} onChange={(e) => setText(e.target.value)} className="h-9 w-56 max-md:w-full rounded-md border border-line bg-bg px-3 text-sm" />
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
          <Table label="Wall jacks" columns={can(me, 'inventory.edit') ? [...COLUMNS, edit] : COLUMNS} rows={rows} rowKey={(j) => String(j.port.id)} loading={all.isPending} empty="No wall jack fits." />
        </div>
      )}
      {importing && <ImportDialog onClose={() => setImporting(false)} />}
      {editing && <JackDialog port={editing.port.id} at={`${editing.host.name} ${editing.port.name}`} jack={editing} onClose={() => setEditing(null)} />}
    </div>
  )
}
