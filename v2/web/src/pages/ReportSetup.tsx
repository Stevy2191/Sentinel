import { useState } from 'react'
import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useNavigate, useParams, useSearchParams } from 'react-router'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { useCrumb } from '../app/crumb'
import { usePageTitle } from '../app/page-title'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { UnsavedGuard } from '../feedback/UnsavedGuard'
import { useSettled } from '../list/picking'
import { setupOf, type SavedReport } from '../reports/api'
import { CoversPane } from '../reports/CoversPane'
import { LookPane } from '../reports/LookPane'
import { PaperSheet } from '../reports/PaperSheet'
import { PartList } from '../reports/PartList'
import { SendPane } from '../reports/SendPane'
import { startOf } from '../reports/starts'
import type { Look, Paper, Setup } from '../reports/types'
import { useLogo } from '../reports/logo'
import { useTimeZone } from '../time/useTimeZone'
import { Button, Modal, Tabs, useToast } from '../ui'

type Pane = 'parts' | 'covers' | 'look' | 'send'

/** Puts a report together: what is in it on the right, how it looks on the left. */
export function ReportSetup() {
  const { id } = useParams()
  const [params] = useSearchParams()
  const zone = useTimeZone()
  const saved = useQuery({ queryKey: ['reports', 'setup', id], queryFn: ({ signal }) => api<SavedReport>('GET', `/report-setups/${id}`, undefined, signal), enabled: id !== undefined })
  const look = useQuery({ queryKey: ['reports', 'look'], queryFn: ({ signal }) => api<Look>('GET', '/reports/look', undefined, signal), enabled: id === undefined })
  const failed = saved.error ?? look.error
  if (failed) return <ErrorState error={failed} what="the report" onRetry={() => void (id ? saved : look).refetch()} full />
  if (id === undefined) return look.data ? <Editor key="new" start={startOf(params.get('from'), zone, look.data)} /> : <Loading full />
  return saved.data ? <Editor key={id} start={setupOf(saved.data)} saved={saved.data} /> : <Loading full />
}

function Editor({ start, saved }: { start: Setup; saved?: SavedReport }) {
  const [setup, setSetup] = useState(start)
  const [pane, setPane] = useState<Pane>('parts')
  const [chosen, setChosen] = useState<string | null>(null)
  const [deleting, setDeleting] = useState(false)
  const client = useQueryClient()
  const go = useNavigate()
  const toast = useToast()
  const { logo, setLogo } = useLogo()
  const name = saved?.name ?? 'New report'
  useCrumb(name)
  usePageTitle(name)
  const change = (to: Partial<Setup>) => setSetup((s) => ({ ...s, ...to }))
  const dirty = JSON.stringify(setup) !== JSON.stringify(start)
  const asked = useSettled(JSON.stringify(setup))
  const preview = useQuery({ queryKey: ['reports', 'preview', asked], queryFn: ({ signal }) => api<Paper>('POST', '/report-setups/preview', JSON.parse(asked), signal), placeholderData: keepPreviousData, retry: false })
  const save = useMutation({
    mutationFn: () => (saved ? api<SavedReport>('PUT', `/report-setups/${saved.id}`, setup) : api<SavedReport>('POST', '/report-setups', setup)),
    onSuccess: async (r) => {
      client.setQueryData(['reports', 'setup', String(r.id)], r)
      setSetup(setupOf(r))
      await client.invalidateQueries({ queryKey: ['reports'] })
      toast.push({ kind: 'success', title: 'Report saved' })
      if (!saved) void go(`/reports/saved/${r.id}`, { replace: true })
    },
  })
  const make = useMutation({
    mutationFn: () => api<{ id: number }>('POST', `/report-setups/${saved?.id}/make`),
    onSuccess: async ({ id }) => {
      await client.invalidateQueries({ queryKey: ['reports'] })
      void go(`/reports/${id}`)
    },
  })
  const remove = useMutation({
    mutationFn: () => api('DELETE', `/report-setups/${saved?.id}`),
    onSuccess: async () => {
      void go('/reports?tab=saved')
      await client.invalidateQueries({ queryKey: ['reports', 'saved'] })
    },
  })
  const error = (field: string) => fieldError(save.error, field)
  const paper = preview.data
  return (
    <div className="flex flex-col gap-4 md:h-full">
      <UnsavedGuard dirty={dirty && !save.isPending && !remove.isSuccess} />
      <div className="flex flex-wrap items-center gap-3">
        <input aria-label="Name of the report" value={setup.name} maxLength={150} placeholder="Name of the report" onChange={(e) => change({ name: e.target.value })} className="h-11 min-w-0 flex-1 rounded-md border border-transparent bg-transparent px-2 text-2xl font-semibold hover:border-line focus:border-line" />
        <div className="flex flex-wrap gap-2">
          {saved && <Button onClick={() => setDeleting(true)}>Delete</Button>}
          {saved && (
            <Button disabled={dirty} title={dirty ? 'Save it first' : undefined} busy={make.isPending} onClick={() => make.mutate()}>
              Make it now
            </Button>
          )}
          <Button variant="primary" busy={save.isPending} disabled={!setup.name.trim() || (saved && !dirty)} onClick={() => save.mutate()}>
            Save
          </Button>
        </div>
      </div>
      <FormError error={save.error ?? make.error ?? remove.error} shown={['period', 'minutes', 'time', 'zone', 'emails']} />
      <div className="grid min-h-0 flex-1 grid-cols-[minmax(0,1fr)] gap-5 md:grid-cols-[minmax(0,1fr)_22rem]">
        <div className="min-h-0 rounded-lg bg-raised/50 p-3 sm:p-6 md:overflow-y-auto">
          {paper ? <PaperSheet paper={paper} logo={setup.look.logo ? logo : null} chosen={pane === 'parts' ? chosen : null} onChoose={(id) => (setPane('parts'), setChosen(id))} /> : preview.error ? <ErrorState error={preview.error} what="the preview" onRetry={() => void preview.refetch()} /> : <Loading />}
        </div>
        <section aria-label="What is in it" className="min-h-0 rounded-lg bg-surface light-edge p-4 md:overflow-y-auto">
          <Tabs<Pane>
            label="Set up the report"
            value={pane}
            onChange={setPane}
            items={[
              { key: 'parts', label: 'Parts' },
              { key: 'covers', label: 'Covers' },
              { key: 'look', label: 'Look' },
              { key: 'send', label: 'Send' },
            ]}
          >
            {pane === 'parts' && <PartList kind={setup.kind} parts={setup.parts} chosen={chosen} onChoose={setChosen} onChange={(parts) => change({ parts })} />}
            {pane === 'covers' && <CoversPane setup={setup} onChange={change} error={error} />}
            {pane === 'look' && <LookPane setup={setup} onChange={change} logo={logo} onLogo={setLogo} />}
            {pane === 'send' && <SendPane setup={setup} onChange={change} error={error} next={dirty ? null : saved?.next_at} problem={saved?.problem} />}
          </Tabs>
        </section>
      </div>
      {deleting && (
        <Modal
          open
          size="sm"
          onClose={() => setDeleting(false)}
          title="Delete this saved report?"
          footer={
            <>
              <Button onClick={() => setDeleting(false)}>Cancel</Button>
              <Button variant="danger" busy={remove.isPending} onClick={() => remove.mutate()}>
                Delete
              </Button>
            </>
          }
        >
          <p className="text-sm">It is not made or sent any more. Reports already made from it stay.</p>
        </Modal>
      )}
    </div>
  )
}
