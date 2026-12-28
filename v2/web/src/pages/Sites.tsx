import { Link } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import { canEverywhere, useMe } from '../auth/session'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { useFolders } from '../inventory/queries'
import { TONES } from '../status/states'
import { CellChip } from '../surveillance/CellChip'
import { look, useSurveillance, worst } from '../surveillance/surveillance'
import { Table, buttonClass, cx, type Column } from '../ui'

interface Row {
  id: number
  name: string
  address: string
  hosts: number
}

/** Every site and how it is. */
export function Sites() {
  const folders = useFolders()
  const board = useSurveillance()
  const mayEdit = canEverywhere(useMe(), 'inventory.edit')
  const rows: Row[] = (folders.data ?? []).filter((f) => f.site).map((f) => ({ id: f.id, name: f.name, address: f.site?.address ?? '', hosts: f.hosts }))
  const cells = (id: number) => board.data?.sites.find((s) => s.id === id)?.cells ?? []
  const columns: Column<Row>[] = [
    {
      key: 'state',
      phone: 'mark',
      header: 'State',
      render: (r) => {
        const all = cells(r.id)
        const state = look(worst(all))
        return all.length === 0 ? (
          '—'
        ) : (
          <span title={state.name} className={cx('whitespace-nowrap rounded-full px-2.5 py-0.5 text-xs font-semibold', TONES[state.tone])}>
            <span aria-hidden>{state.icon}</span> {state.word}
          </span>
        )
      },
    },
    {
      key: 'name',
      phone: 'title',
      header: 'Site',
      sortValue: (r) => r.name,
      render: (r) => (
        <Link to={`/sites/${r.id}`} className="font-medium text-brand hover:underline">
          {r.name}
        </Link>
      ),
    },
    { key: 'address', header: 'Address', sortValue: (r) => r.address, render: (r) => r.address || '—' },
    { key: 'hosts', header: 'Hosts', align: 'right', sortValue: (r) => r.hosts, render: (r) => r.hosts },
    {
      key: 'roles',
      header: 'By role',
      render: (r) => (
        <span className="flex flex-wrap gap-2">
          {cells(r.id).map((c) => (
            <CellChip key={c.tag ?? 0} cell={c} site={r.id} />
          ))}
        </span>
      ),
    },
  ]
  return (
    <div className="flex flex-col gap-4 md:h-full md:min-h-[32rem]">
      <PageHeader
        title="Sites"
        actions={
          <>
            <Link to="/maps" className={buttonClass()}>
              Map view
            </Link>
            {mayEdit && (
              <Link to="/config/folders" className={buttonClass()}>
                Folders and sites
              </Link>
            )}
          </>
        }
      />
      {folders.isError && !folders.data ? (
        <ErrorState error={folders.error} what="the sites" onRetry={() => void folders.refetch()} />
      ) : (
        <div className="min-h-0 flex-1">
          <Table
            label="Sites"
            columns={columns}
            rows={rows}
            rowKey={(r) => String(r.id)}
            loading={folders.isPending}
            empty={<EmptyState title="No sites yet">A site is a place, such as HQ. Add one under Folders and sites.</EmptyState>}
          />
        </div>
      )}
    </div>
  )
}
