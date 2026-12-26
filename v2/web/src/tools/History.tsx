import { useState } from 'react'
import { Link } from 'react-router'
import { ErrorState } from '../feedback/ErrorState'
import { Time } from '../time/Time'
import { Button, Select, Table, TextInput, type Column } from '../ui'
import { RunStatus } from './RunView'
import { TOOL_NAMES, useRuns, type Run, type Tool } from './tools'

const COLUMNS: Column<Run>[] = [
  { key: 'when', header: 'When', render: (r) => <Time at={r.started_at} /> },
  { key: 'tool', header: 'Tool', render: (r) => TOOL_NAMES[r.tool] },
  {
    key: 'target',
    header: 'Target',
    render: (r) => (
      <Link to={`/tools/network?${new URLSearchParams({ tool: r.tool, run: String(r.id) })}`} className="break-all font-medium text-brand hover:underline">
        {r.target}
      </Link>
    ),
  },
  { key: 'summary', header: 'Result', render: (r) => (r.status === 'done' ? r.summary : <span className="flex flex-wrap items-center gap-2"><RunStatus status={r.status} /> {r.error ?? r.summary}</span>) },
  { key: 'from', header: 'From', render: (r) => r.from?.name ?? 'Sentinel server' },
  { key: 'by', header: 'By', render: (r) => r.by },
]

/** What was run, the newest first. */
export function History() {
  const [tool, setTool] = useState<Tool | ''>('')
  const [text, setText] = useState('')
  // The first run of each page that was turned; the last one is shown.
  const [pages, setPages] = useState<number[]>([])
  const runs = useRuns(tool, text.trim(), pages.at(-1) ?? null)
  const items = runs.data?.items ?? []
  const oldest = items.at(-1)
  return (
    <section aria-label="History" className="flex min-h-80 flex-1 flex-col gap-3">
      <div className="flex flex-wrap items-end gap-3">
        <div className="w-44">
          <Select
            label="Tool"
            options={[{ value: '', label: 'All' }, ...Object.entries(TOOL_NAMES).map(([value, label]) => ({ value, label }))]}
            value={tool}
            onChange={(e) => {
              setTool(e.target.value as Tool | '')
              setPages([])
            }}
          />
        </div>
        <div className="min-w-0 flex-[0_1_20rem]">
          <TextInput
            label="Target, device or person"
            type="search"
            autoComplete="off"
            value={text}
            onChange={(e) => {
              setText(e.target.value)
              setPages([])
            }}
          />
        </div>
      </div>
      {runs.isError ? (
        <ErrorState error={runs.error} what="the history" onRetry={() => void runs.refetch()} />
      ) : (
        <div className="min-h-0 flex-1">
          <Table label="History" columns={COLUMNS} rows={items} rowKey={(r) => String(r.id)} loading={runs.isPending} empty={tool || text ? 'Nothing fits.' : 'Nobody has run a tool in the last 90 days.'} />
        </div>
      )}
      <div className="flex items-center gap-3 text-sm text-muted">
        Kept for 90 days
        <span className="ml-auto flex gap-2">
          <Button size="sm" disabled={pages.length === 0} onClick={() => setPages(pages.slice(0, -1))}>
            Newer
          </Button>
          <Button size="sm" disabled={!runs.data?.more || !oldest} onClick={() => oldest && setPages([...pages, oldest.id])}>
            Older
          </Button>
        </span>
      </div>
    </section>
  )
}
