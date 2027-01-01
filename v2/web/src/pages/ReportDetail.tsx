import { useEffect, useRef, useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link, useNavigate, useParams } from 'react-router'
import { api } from '../api/client'
import { useCrumb } from '../app/crumb'
import { usePageTitle } from '../app/page-title'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { CAUSES, type Report } from '../reports/api'
import { EditBlock } from '../reports/EditBlock'
import { EditText } from '../reports/EditText'
import { EmailReport } from '../reports/EmailReport'
import { FollowUps } from '../reports/FollowUps'
import { useLogo } from '../reports/logo'
import { PaperSheet } from '../reports/PaperSheet'
import { PartList } from '../reports/PartList'
import type { PaperSection, Part } from '../reports/types'
import { Time } from '../time/Time'
import { Button, buttonClass, Modal, Select, Tabs, useToast } from '../ui'
import { Chip } from '../ui/Chip'

type Pane = 'parts' | 'incident' | 'follow-ups'
const WORDS = ['summary', 'cause']
const HINT = 'Write here. A line that begins with “- ” becomes a point in a list.'

/** One report on paper. A draft takes words and changes; a final one only shows. */
export function ReportDetail() {
  const { id = '' } = useParams()
  const report = useQuery({ queryKey: ['reports', 'one', id], queryFn: ({ signal }) => api<Report>('GET', `/reports/${id}`, undefined, signal) })
  if (report.data) return <Sheet key={`${report.data.id}-${report.data.version}`} report={report.data} />
  if (report.error)
    return (
      <ErrorState error={report.error} what="the report" onRetry={() => void report.refetch()} full>
        <Link to="/reports" className={buttonClass()}>
          All reports
        </Link>
      </ErrorState>
    )
  return <Loading full />
}

function Sheet({ report: r }: { report: Report }) {
  const client = useQueryClient()
  const go = useNavigate()
  const toast = useToast()
  const { logo } = useLogo()
  const [pane, setPane] = useState<Pane>('parts')
  const [chosen, setChosen] = useState<string | null>(null)
  const [dialog, setDialog] = useState<'email' | 'final' | 'delete' | null>(null)
  const [parts, setParts] = useTyped(r.parts, (to) => save.mutate({ parts: to }))
  useCrumb(r.title)
  usePageTitle(r.title)
  const draft = r.status === 'draft' && r.can_change
  const show = (now: Report) => client.setQueryData(['reports', 'one', String(r.id)], now)
  const save = useMutation({
    mutationFn: (to: { title?: string; parts?: Part[]; words?: Record<string, string | null>; cause?: string | null }) => api<Report>('PATCH', `/reports/${r.id}`, to),
    // One after the other, so the last change wins.
    scope: { id: `report-${r.id}` },
    onSuccess: show,
  })
  const act = useMutation({
    mutationFn: (what: 'final' | 'reopen' | 'layout') => api<Report>('POST', `/reports/${r.id}/${what}`),
    // After what was typed last.
    scope: { id: `report-${r.id}` },
    onSuccess: async (now, what) => {
      if (what === 'layout') return toast.push({ kind: 'success', title: 'New incident reports begin like this one' })
      show(now)
      setDialog(null)
      await client.invalidateQueries({ queryKey: ['reports'] })
    },
  })
  const remove = useMutation({
    mutationFn: () => api('DELETE', `/reports/${r.id}`),
    onSuccess: async () => {
      void go('/reports')
      await client.invalidateQueries({ queryKey: ['reports', 'list'] })
    },
  })
  const wordsOf = (id: string) => Object.keys(r.words).filter((k) => k === id || k.startsWith(`${id}/`))
  const changed = (p: Part) => wordsOf(p.id).length > 0 || [p.without, p.added, p.notes].some((l) => l?.length)
  const reset = (p: Part) => {
    save.mutate({ words: Object.fromEntries(wordsOf(p.id).map((k) => [k, null])) })
    setParts(parts.map((x) => (x.id === p.id ? { ...x, without: [], added: [], notes: [] } : x)))
  }
  const edit = (s: PaperSection) => {
    const part = parts.find((p) => p.id === s.id)
    if (!part) return undefined
    if (part.kind === 'text') return <EditText long label={s.title || 'Text'} max={5000} value={part.text ?? ''} placeholder={HINT} onSave={(text) => setParts(parts.map((p) => (p.id === s.id ? { ...p, text } : p)))} className="leading-relaxed" />
    if (WORDS.includes(s.kind)) return <EditText long label={s.title || 'Summary'} max={20000} value={ownWords(s)} placeholder={HINT} onSave={(text) => save.mutate({ words: { [s.id]: text } })} className="leading-relaxed" />
    // Follow-ups have a tab of their own.
    if (s.kind === 'follow_ups') return undefined
    const keys = (r.rows[s.id] ?? []).filter((x) => !x.out).map((x) => x.key)
    return (
      <div className="space-y-3">
        {s.blocks.map((b, n) => (
          <EditBlock key={n} block={b} part={part} keys={keys} onWords={(row, column, text) => save.mutate({ words: { [`${s.id}/${row}/${column}`]: text } })} onPart={(to) => setParts(parts.map((p) => (p.id === s.id ? { ...p, ...to } : p)))} />
        ))}
      </div>
    )
  }
  return (
    <div className="flex flex-col gap-4 md:h-full">
      <div className="flex flex-wrap items-center gap-3">
        {draft ? (
          <TitleBox value={r.title} onSave={(title) => save.mutate({ title })} />
        ) : (
          <h1 className="min-w-0 break-words text-2xl font-semibold">{r.title}</h1>
        )}
        {r.status === 'draft' ? <Chip kind="warn">Draft</Chip> : <Chip kind="ok">✓ Final{r.version > 1 && `, version ${r.version}`}</Chip>}
        <div className="ml-auto flex flex-wrap gap-2">
          {r.can_change && <Button onClick={() => setDialog('delete')}>Delete</Button>}
          <a href={`/api/v2/reports/${r.id}/file?as=docx`} className={buttonClass()}>
            Word
          </a>
          <a href={`/api/v2/reports/${r.id}/file?as=pdf`} className={buttonClass()}>
            PDF
          </a>
          {r.can_change && <Button onClick={() => setDialog('email')}>Email</Button>}
          {r.can_change &&
            (draft ? (
              <Button variant="primary" onClick={() => setDialog('final')}>
                Make final
              </Button>
            ) : (
              <Button busy={act.isPending} onClick={() => act.mutate('reopen')}>
                Correct it
              </Button>
            ))}
        </div>
      </div>
      {r.versions.length > 0 && (
        <p className="-mt-2 flex flex-wrap gap-x-4 gap-y-1 px-2 text-sm text-muted">
          {r.versions.map((v) => (
            <a key={v.version} href={`/api/v2/reports/${r.id}/file?as=pdf&version=${v.version}`} className="text-brand hover:underline">
              Version {v.version}, <Time at={v.final_at} />
            </a>
          ))}
        </p>
      )}
      <FormError error={save.error ?? act.error ?? remove.error} />
      <div className={draft ? 'grid min-h-0 flex-1 grid-cols-[minmax(0,1fr)] gap-5 md:grid-cols-[minmax(0,1fr)_22rem]' : 'grid min-h-0 flex-1 grid-cols-[minmax(0,1fr)]'}>
        <div className="min-h-0 rounded-lg bg-raised/50 p-3 sm:p-6 md:overflow-y-auto">
          <PaperSheet
            paper={r.paper}
            logo={r.paper.look.logo ? logo : null}
            chosen={draft && pane === 'parts' ? chosen : null}
            onChoose={draft ? (id) => (setPane('parts'), setChosen(id)) : undefined}
            body={draft ? edit : undefined}
            onAround={draft ? (key, text) => save.mutate({ words: { [key]: text } }) : undefined}
          />
        </div>
        {draft && (
          <section aria-label="What is in it" className="min-h-0 rounded-lg bg-surface light-edge p-4 md:overflow-y-auto">
            <Tabs<Pane>
              label="Work on the report"
              value={pane}
              onChange={setPane}
              items={[
                { key: 'parts', label: 'Parts' },
                ...(r.kind === 'incident' ? [{ key: 'incident' as const, label: 'Incident' }] : []),
                { key: 'follow-ups', label: 'Follow-ups', count: r.follow_ups.length },
              ]}
            >
              {pane === 'parts' && (
                <div className="space-y-4">
                  <PartList kind={r.kind} parts={parts} entries={r.entries} values={r.values} rows={r.rows} changed={changed} onReset={reset} chosen={chosen} onChoose={setChosen} onChange={setParts} />
                  {r.kind === 'incident' && (
                    <Button size="sm" variant="ghost" busy={act.isPending} onClick={() => act.mutate('layout')}>
                      Use these parts for new incident reports
                    </Button>
                  )}
                </div>
              )}
              {pane === 'incident' && (
                <div className="space-y-4">
                  <Select label="Cause" value={r.cause ?? ''} onChange={(e) => save.mutate({ cause: e.target.value || null })} options={[{ value: '', label: 'Not known yet' }, ...CAUSES]} />
                  <div>
                    <h3 className="mb-1.5 text-sm font-medium">Made from</h3>
                    <ul className="space-y-1.5 text-sm">
                      {r.problems.map((p) => (
                        <li key={p.id}>
                          <Link to={`/problems/${p.id}`} className="text-brand hover:underline">
                            {p.title}
                          </Link>
                        </li>
                      ))}
                    </ul>
                  </div>
                </div>
              )}
              {pane === 'follow-ups' && <FollowUps report={r} />}
            </Tabs>
          </section>
        )}
      </div>
      {dialog === 'email' && <EmailReport report={r} onClose={() => setDialog(null)} />}
      {dialog === 'final' && (
        <Modal
          open
          size="sm"
          onClose={() => setDialog(null)}
          title="Make it final?"
          footer={
            <>
              <Button onClick={() => setDialog(null)}>Cancel</Button>
              <Button variant="primary" busy={act.isPending} onClick={() => act.mutate('final')}>
                Make final
              </Button>
            </>
          }
        >
          <p className="text-sm">Its facts and words stay as they are now. To change something later, press “Correct it”: that makes a new version.{r.send_after && ' It also goes out to the people of its schedule now.'}</p>
        </Modal>
      )}
      {dialog === 'delete' && (
        <Modal
          open
          size="sm"
          onClose={() => setDialog(null)}
          title="Delete this report?"
          footer={
            <>
              <Button onClick={() => setDialog(null)}>Cancel</Button>
              <Button variant="danger" busy={remove.isPending} onClick={() => remove.mutate()}>
                Delete
              </Button>
            </>
          }
        >
          <p className="text-sm">{r.title} and all its versions are gone then. Its follow-ups stay.</p>
        </Modal>
      )}
    </div>
  )
}

/** What stands there: what Sentinel wrote, or what people made of it. */
const ownWords = (s: PaperSection) => s.blocks.map((b) => (b.type === 'words' ? b.text : '')).join('')

/** Saves what was typed a moment after the last key, and when it is left. */
function useTyped<T>(value: T, onSave: (to: T) => void) {
  const [text, setText] = useState(value)
  const sent = useRef(value)
  const save = useRef(onSave)
  useEffect(() => {
    save.current = onSave
  })
  const now = useRef(text)
  useEffect(() => {
    now.current = text
    const t = setTimeout(() => {
      if (text !== sent.current) save.current((sent.current = text))
    }, 800)
    return () => clearTimeout(t)
  }, [text])
  useEffect(
    () => () => {
      if (now.current !== sent.current) save.current(now.current)
    },
    [],
  )
  const left = () => {
    if (text !== sent.current) save.current((sent.current = text))
  }
  return [text, setText, left] as const
}

function TitleBox({ value, onSave }: { value: string; onSave: (text: string) => void }) {
  const [text, setText, left] = useTyped(value, (t) => t.trim() && onSave(t.trim()))
  return <input aria-label="Title" value={text} maxLength={150} onChange={(e) => setText(e.target.value)} onBlur={left} className="h-11 min-w-0 flex-1 rounded-md border border-transparent bg-transparent px-2 text-2xl font-semibold hover:border-line focus:border-line" />
}
