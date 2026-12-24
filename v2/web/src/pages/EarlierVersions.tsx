import { useState } from 'react'
import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { fieldLines, partText, summary, type ConfigChange, type RestorePlan, type Version } from '../audit/versions'
import { useStepUp } from '../auth/step-up'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { LIVE } from '../live/live'
import { Time } from '../time/Time'
import { Button, Modal, Table, useToast, type Column } from '../ui'

const PAGE = 50
const at = (seconds: number) => new Date(seconds * 1000).toISOString()

/** Every saved version of the configuration, and the way back to one. */
export function EarlierVersions() {
  // The last version of each page before this one.
  const [pages, setPages] = useState<number[]>([])
  const [open, setOpen] = useState<Version | null>(null)
  const before = pages.at(-1)
  const list = useQuery({
    queryKey: ['config-versions', before],
    queryFn: ({ signal }) => api<Version[]>('GET', `/config-versions${before ? `?before=${before}` : ''}`, undefined, signal),
    placeholderData: keepPreviousData,
    refetchInterval: 20_000,
    meta: LIVE,
  })
  const rows = list.data ?? []
  const last = rows.at(-1)
  const columns: Column<Version>[] = [
    { key: 'at', header: 'Saved', width: 'w-40', render: (v) => <Time at={at(v.at)} /> },
    { key: 'people', header: 'Changed by', width: 'w-1/5', render: (v) => <span className="break-words">{v.people.join(', ') || <span className="text-muted">—</span>}</span> },
    {
      key: 'changes',
      header: 'What changed',
      render: (v) => (
        <span className="break-words">
          {v.restored_from !== null && (
            <span className="block">
              Went back to <Time at={at(v.restored_from)} />
            </span>
          )}
          <span className={v.restored_from === null ? undefined : 'text-muted'}>{summary(v)}</span>
        </span>
      ),
    },
    {
      key: 'open',
      header: '',
      width: 'w-28',
      align: 'right',
      render: (v) => (
        <Button size="sm" onClick={() => setOpen(v)} aria-label={`Look at version ${v.id}`}>
          Look
        </Button>
      ),
    },
  ]
  return (
    <div className="flex h-full flex-col gap-4">
      <PageHeader title="Earlier versions" />
      {list.error ? (
        <ErrorState error={list.error} what="the versions" onRetry={() => void list.refetch()} />
      ) : (
        <div className="min-h-72 flex-1">
          <Table label="Versions" columns={columns} rows={rows} rowKey={(v) => String(v.id)} loading={list.isPending} empty="Nothing is saved yet. The first version comes within a minute." />
        </div>
      )}
      {(pages.length > 0 || rows.length === PAGE) && (
        <div className="flex justify-end gap-2">
          <Button disabled={pages.length === 0} onClick={() => setPages((p) => p.slice(0, -1))}>
            Newer
          </Button>
          <Button disabled={rows.length < PAGE || !last || last.first} onClick={() => last && setPages((p) => [...p, last.id])}>
            Older
          </Button>
        </div>
      )}
      {open && <VersionDialog version={open} onClose={() => setOpen(null)} />}
    </div>
  )
}

function VersionDialog({ version, onClose }: { version: Version; onClose: () => void }) {
  const guard = useStepUp()
  const toast = useToast()
  const client = useQueryClient()
  const plan = useQuery({
    queryKey: ['config-version-plan', version.id],
    queryFn: ({ signal }) => api<RestorePlan>('POST', `/config-versions/${version.id}/preview`, undefined, signal),
    gcTime: 0,
    refetchOnWindowFocus: false,
  })
  const restore = useMutation({
    mutationFn: (based_on: string) => guard(() => api<RestorePlan>('POST', `/config-versions/${version.id}/restore`, { based_on })),
    onSuccess: async () => {
      onClose()
      toast.push({ kind: 'success', title: 'The configuration is back to that version' })
      await client.invalidateQueries()
    },
    // It says that something changed since: show what it would do now.
    onError: () => void plan.refetch(),
  })
  const p = plan.data
  const same = p?.changes.length === 0
  return (
    <Modal
      open
      onClose={onClose}
      title={`Version ${version.id}`}
      size="lg"
      footer={
        <>
          <a href={`/api/v2/config-versions/${version.id}/document`} download={`sentinel-config-${version.id}.json`} className="mr-auto self-center text-sm text-brand hover:underline">
            Download
          </a>
          <Button onClick={onClose}>{same ? 'Close' : 'Cancel'}</Button>
          {!same && (
            <Button variant="primary" disabled={!p} busy={restore.isPending} onClick={() => p && restore.mutate(p.based_on)}>
              Go back to this version
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-5 text-sm">
        <p className="text-muted">
          Saved <Time at={at(version.at)} />
          {version.people.length > 0 && ` after changes by ${version.people.join(', ')}`}
        </p>
        {plan.error ? (
          <ErrorState error={plan.error} what="what would change" onRetry={() => void plan.refetch()} />
        ) : !p ? (
          <Loading />
        ) : same ? (
          <p>{p.kept.length > 0 ? 'Everything that can go back is as it was in this version.' : 'The configuration is the same as in this version.'}</p>
        ) : (
          <Changes title="What going back changes" changes={p.changes} />
        )}
        {p && p.kept.length > 0 && (
          <section aria-label="What stays as it is">
            <h3 className="mb-2 font-semibold">What stays as it is</h3>
            <ul className="space-y-2">
              {p.kept.map((k) => (
                <li key={`${k.part} ${k.name}`} className="break-words">
                  {partText(k)}
                  <span className="block text-muted">{k.why}</span>
                </li>
              ))}
            </ul>
          </section>
        )}
        {version.changes.length > 0 && (
          <details>
            <summary className="cursor-pointer text-muted">What was changed in this version</summary>
            <div className="mt-3">
              <Changes title="What was changed in this version" changes={version.changes} />
            </div>
          </details>
        )}
        <FormError error={restore.error} />
      </div>
    </Modal>
  )
}

const MARK = { added: ['+', 'text-ok'], changed: ['~', 'text-warn'], removed: ['−', 'text-crit'] } as const

function Changes({ title, changes }: { title: string; changes: ConfigChange[] }) {
  return (
    <section aria-label={title}>
      <h3 className="mb-2 font-semibold">{title}</h3>
      <ul className="space-y-2">
        {changes.map((c, i) => (
          <li key={i} className="flex gap-2">
            <span aria-hidden className={`w-3 shrink-0 font-mono ${MARK[c.action][1]}`}>
              {MARK[c.action][0]}
            </span>
            <span className="min-w-0 break-words">
              {partText(c)} <span className="text-muted">{c.action}</span>
              {fieldLines(c).map((l) => (
                <span key={l} className="block text-muted">
                  {l}
                </span>
              ))}
            </span>
          </li>
        ))}
      </ul>
    </section>
  )
}
