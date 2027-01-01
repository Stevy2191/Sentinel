import { useMemo, useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link, useSearchParams } from 'react-router'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { ErrorState } from '../feedback/ErrorState'
import { EmptyState } from '../feedback/EmptyState'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { SiftedTable } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { useFollowUps, useReports, useSavedReports, type FollowUp, type ReportRow, type SavedReport } from '../reports/api'
import { dayText } from '../reports/due'
import { FollowUpForm } from '../reports/FollowUps'
import { NewReport } from '../reports/NewReport'
import { scheduleText } from '../reports/periods'
import { Time } from '../time/Time'
import { Button, Tabs, type Column } from '../ui'
import { Chip } from '../ui/Chip'

const TABS = ['made', 'saved', 'follow-ups'] as const
type Tab = (typeof TABS)[number]

/** Reports that were made, those that make themselves, and what is still to do. */
export function Reports() {
  const [params, setParams] = useSearchParams()
  const tab = TABS.find((t) => t === params.get('tab')) ?? 'made'
  const mayMake = can(useMe(), 'reports.manage')
  const [adding, setAdding] = useState(false)
  const made = useReports()
  const saved = useSavedReports()
  const todo = useFollowUps()
  const open = todo.data?.filter((f) => !f.done_at).length
  return (
    <div className="flex flex-col gap-4 md:h-full">
      <PageHeader
        title="Reports"
        actions={
          mayMake && (
            <Button variant="primary" onClick={() => setAdding(true)}>
              + New report
            </Button>
          )
        }
      />
      <Tabs<Tab>
        label="Reports"
        fill
        value={tab}
        onChange={(t) => setParams(t === 'made' ? {} : { tab: t }, { replace: true })}
        items={[
          { key: 'made', label: 'Reports', count: made.data?.length },
          { key: 'saved', label: 'Saved and scheduled', count: saved.data?.length },
          { key: 'follow-ups', label: 'Follow-ups', count: open },
        ]}
      >
        {tab === 'made' ? <Made of={made} /> : tab === 'saved' ? <Saved of={saved} mayMake={mayMake} /> : <Todo of={todo} mayChange={mayMake} />}
      </Tabs>
      {adding && <NewReport onClose={() => setAdding(false)} />}
    </div>
  )
}

interface Loaded<T> {
  data: T[] | undefined
  error: Error | null
  refetch: () => unknown
}

const NAME = 'font-medium text-brand hover:underline'

const MADE: Column<ReportRow>[] = [
  { key: 'title', header: 'Report', sortValue: (r) => r.title, render: (r) => <Link to={`/reports/${r.id}`} className={NAME}>{r.title}</Link> },
  { key: 'kind', header: 'About', sortValue: (r) => r.kind, render: (r) => (r.kind === 'incident' ? 'One incident' : 'A period') },
  { key: 'covers', header: 'Covers', render: (r) => r.covers },
  { key: 'status', header: 'Status', sortValue: (r) => (r.status === 'draft' ? 0 : r.sent_at ? 2 : 1), render: (r) => (r.status === 'draft' ? <Chip kind="warn">Draft</Chip> : r.sent_at ? 'Sent' : 'Final') },
  { key: 'made', header: 'Made', sortValue: (r) => Date.parse(r.made_at), render: (r) => <Time at={r.made_at} /> },
  { key: 'by', header: 'By', sortValue: (r) => r.made_by ?? 'Schedule', render: (r) => r.made_by ?? <span className="text-muted">Schedule</span> },
]
const MADE_FACETS: Facet<ReportRow>[] = [
  { key: 'kind', label: 'About', of: (r) => ({ key: r.kind, name: r.kind === 'incident' ? 'One incident' : 'A period' }) },
  { key: 'status', label: 'Status', of: (r) => (r.status === 'draft' ? { key: 'draft', name: 'Draft' } : { key: 'final', name: 'Final' }) },
]
const madeText = (r: ReportRow) => [r.title, r.covers, r.made_by]

function Made({ of }: { of: Loaded<ReportRow> }) {
  if (!of.data) return of.error ? <ErrorState error={of.error} what="the reports" onRetry={() => void of.refetch()} /> : <Loading />
  return <SiftedTable label="Reports" placeholder="Search reports" rows={of.data} columns={MADE} rowKey={(r) => String(r.id)} facets={MADE_FACETS} search={madeText} usual={MADE_FIRST} empty={<EmptyState title="No reports yet" />} />
}
const MADE_FIRST = { key: 'made', dir: 'desc' } as const

const SAVED = (mayMake: boolean): Column<SavedReport>[] => [
  { key: 'name', header: 'Report', sortValue: (r) => r.name, render: (r) => (mayMake ? <Link to={`/reports/saved/${r.id}`} className={NAME}>{r.name}</Link> : <span className="font-medium">{r.name}</span>) },
  { key: 'about', header: 'Covers', render: (r) => r.about },
  { key: 'when', header: 'Schedule', sortValue: (r) => scheduleText(r.schedule), render: (r) => (r.schedule.on ? scheduleText(r.schedule) : <span className="text-muted">None</span>) },
  { key: 'to', header: 'Goes to', sortValue: (r) => r.goes_to.join(', '), render: (r) => r.goes_to.join(', ') },
  { key: 'next', header: 'Next', sortValue: (r) => (r.next_at ? Date.parse(r.next_at) : null), render: (r) => r.next_at && <Time at={r.next_at} /> },
  { key: 'last', header: 'Last', sortValue: (r) => (r.last_at ? Date.parse(r.last_at) : null), render: (r) => (r.problem ? <span title={r.problem}><Chip kind="crit">✕ Not sent</Chip></span> : r.last_at && r.last_report ? <Link to={`/reports/${r.last_report}`} className="text-brand hover:underline"><Time at={r.last_at} /></Link> : null) },
]
const savedText = (r: SavedReport) => [r.name, r.about, ...r.goes_to]

function Saved({ of, mayMake }: { of: Loaded<SavedReport>; mayMake: boolean }) {
  const columns = useMemo(() => SAVED(mayMake), [mayMake])
  if (!of.data) return of.error ? <ErrorState error={of.error} what="the saved reports" onRetry={() => void of.refetch()} /> : <Loading />
  return <SiftedTable label="Saved and scheduled" placeholder="Search saved reports" rows={of.data} columns={columns} rowKey={(r) => String(r.id)} search={savedText} empty={<EmptyState title="No saved reports yet" />} />
}

const TODO = (mayChange: boolean, open: (f: FollowUp) => void, done: (f: FollowUp) => void): Column<FollowUp>[] => [
  ...(mayChange ? [{ key: 'done', header: 'Done', render: (f: FollowUp) => <input type="checkbox" aria-label={`${f.text}: done`} checked={false} onChange={() => done(f)} className="h-4 w-4" /> }] : []),
  { key: 'text', header: 'What', sortValue: (f) => f.text, render: (f) => (mayChange ? <button type="button" onClick={() => open(f)} className={NAME}>{f.text}</button> : f.text) },
  { key: 'owner', header: 'Who', sortValue: (f) => f.owner, render: (f) => f.owner },
  { key: 'due', header: 'Due', sortValue: (f) => f.due, render: (f) => f.due && dayText(f.due) },
  { key: 'ticket', header: 'Ticket', sortValue: (f) => f.ticket, render: (f) => f.ticket },
  { key: 'report', header: 'From', sortValue: (f) => f.report?.title, render: (f) => f.report && <Link to={`/reports/${f.report.id}`} className="text-brand hover:underline">{f.report.title}</Link> },
]
const todoText = (f: FollowUp) => [f.text, f.owner, f.ticket, f.report?.title]

function Todo({ of, mayChange }: { of: Loaded<FollowUp>; mayChange: boolean }) {
  const client = useQueryClient()
  const [open, setOpen] = useState<FollowUp | null>(null)
  const { mutate, error } = useMutation({ mutationFn: (f: FollowUp) => api('PATCH', `/reports/follow-ups/${f.id}`, { done: true }), onSuccess: () => client.invalidateQueries({ queryKey: ['reports'] }) })
  const columns = useMemo(() => TODO(mayChange, setOpen, mutate), [mayChange, mutate])
  if (!of.data) return of.error ? <ErrorState error={of.error} what="the follow-ups" onRetry={() => void of.refetch()} /> : <Loading />
  return (
    <>
      <FormError error={error} />
      <SiftedTable label="Follow-ups" placeholder="Search follow-ups" rows={of.data.filter((f) => !f.done_at)} columns={columns} rowKey={(f) => String(f.id)} search={todoText} empty={<EmptyState title="Nothing left to do" />} />
      {open && <FollowUpForm report={null} of={open} onClose={() => setOpen(null)} />}
    </>
  )
}
