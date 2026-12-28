import { useRef, useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useSearchParams } from 'react-router'
import { api } from '../api/client'
import { useCrumb } from '../app/crumb'
import { PageHeader } from '../app/PageHeader'
import { Confirm } from '../feedback/Confirm'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { BrowseList, DeviceList } from '../graphs/BrowsePanel'
import { GraphsTab } from '../graphs/GraphsTab'
import { useHost } from '../host/host'
import { Chart } from '../graphs/Chart'
import { fileName, picture, save as saveFile } from '../graphs/export'
import { COLORS, EMPTY, csv, readView, same, useGraphData, useSavedGraphs, valueName, writeView, type GraphContent, type GraphLine, type GraphValue, type SavedGraph, type View } from '../graphs/graphs'
import { SaveDialog } from '../graphs/SaveDialog'
import { useColorPlaces, useWindow } from '../graphs/use-window'
import { formatValue } from '../status/graph'
import { LONG_SPANS } from '../status/spans'
import { SpanPicker } from '../status/SpanPicker'
import { formatTime } from '../time/format'
import { useTimeZone } from '../time/useTimeZone'
import { fromZoned, toZoned } from '../time/zoned'
import { Button, Checkbox, Popover, Select, TextInput, cx, useToast } from '../ui'

export function Graphs() {
  const saved = useSavedGraphs()
  if (saved.isError) return <ErrorState error={saved.error} what="your graphs" onRetry={() => void saved.refetch()} full />
  if (!saved.data) return <Loading full />
  return <Builder saved={saved.data} />
}

/** Any values of any hosts in one graph. All it shows is in its address. */
function Builder({ saved }: { saved: SavedGraph[] }) {
  const [params, setParams] = useSearchParams()
  const client = useQueryClient()
  const toast = useToast()
  const zone = useTimeZone()
  const charts = useRef<HTMLDivElement>(null)
  const [dialog, setDialog] = useState<'save' | 'rename' | 'delete' | null>(null)
  const view = readView(params, saved)
  const { content } = view
  const host = useHost(view.host ?? 0).data
  const graph = saved.find((g) => g.id === view.saved)
  const show = (next: Partial<View>, replace = true) => setParams(writeView({ ...view, ...next }, saved), { replace, flushSync: true })
  const change = (next: Partial<GraphContent>) => show({ content: { ...content, ...next } })
  useCrumb(graph?.name)

  const [from, to] = useWindow(content.hours, view.between)
  const data = useGraphData(content.series, from, to)
  const old = useGraphData(content.series, from - (to - from), from, view.compare)
  const names = useQuery({
    enabled: content.series.length > 0,
    queryKey: ['graphs', 'values', 'ids', content.series.join()],
    queryFn: ({ signal }) => api<GraphValue[]>('GET', `/graphs/values?ids=${content.series.join()}`, undefined, signal),
    placeholderData: (before) => before,
  })
  const places = useColorPlaces(content.series)
  const place = (id: number) => places[content.series.indexOf(id)] ?? 0
  const lines = content.series.length ? (data.data?.lines.filter((l) => content.series.includes(l.id)) ?? []) : []
  const units = [...new Set(lines.map((l) => l.unit))]
  const step = data.data?.step ?? 0

  const store = useMutation({
    mutationFn: (g: SavedGraph) => api<SavedGraph>('PUT', `/graphs/${g.id}`, { name: g.name, shared: g.shared, content }),
    onSuccess: async (g) => {
      await client.invalidateQueries({ queryKey: ['graphs', 'saved'] })
      toast.push({ kind: 'success', title: `Saved ${g.name}` })
    },
    onError: (e) => toast.push({ kind: 'error', title: 'Could not save the graph', detail: e.message }),
  })
  const remove = useMutation({
    mutationFn: (g: SavedGraph) => api('DELETE', `/graphs/${g.id}`),
    onSuccess: async () => {
      setDialog(null)
      setParams({})
      await client.invalidateQueries({ queryKey: ['graphs', 'saved'] })
    },
  })

  const title = graph?.name ?? 'Graphs'
  const span = `${formatTime(new Date(from * 1000), zone, 'short')} to ${formatTime(new Date(to * 1000), zone, 'short')}`
  const png = async () => {
    const drawn = [...(charts.current?.querySelectorAll<SVGSVGElement>('svg[role=img]') ?? [])]
    const entries = [...(charts.current?.querySelectorAll('[data-entry]') ?? [])].map((of) => ({ of, name: of.getAttribute('data-entry') ?? '' }))
    if (!charts.current || drawn.length === 0) return
    try {
      saveFile(`${fileName(title)}.png`, await picture(drawn, graph ? title : 'Sentinel', span, entries, charts.current))
    } catch (e) {
      toast.push({ kind: 'error', title: 'Could not make the picture', detail: e instanceof Error ? e.message : undefined })
    }
  }
  const missing = names.data && !names.isPlaceholderData ? content.series.filter((id) => !names.data.some((v) => v.id === id)).length : 0
  const drawn = lines.some((l) => l.points.length > 0)

  return (
    <div className="flex min-h-full flex-col gap-4">
      <PageHeader
        title={title}
        detail={graph && `Saved by ${graph.owner}${graph.shared ? ' · shared with everyone' : ''}`}
        actions={
          <>
            {saved.length > 0 && <OpenMenu saved={saved} onOpen={(g) => setParams(g ? { graph: String(g.id) } : {})} />}
            {drawn && (
              <Menu
                label="Export"
                items={[
                  { label: 'Picture (PNG)', run: () => void png() },
                  { label: 'Table (CSV)', run: () => saveFile(`${fileName(title)}.csv`, new Blob([csv(lines, step)], { type: 'text/csv;charset=utf-8' })) },
                ]}
              />
            )}
            {graph?.may_edit && (
              <Menu
                label="More"
                items={[
                  { label: 'Rename or share…', run: () => setDialog('rename') },
                  { label: 'Delete…', run: () => setDialog('delete') },
                ]}
              />
            )}
            {content.series.length > 0 && (
              <Button variant={graph?.may_edit ? 'secondary' : 'primary'} onClick={() => setDialog('save')}>
                Save as…
              </Button>
            )}
            {graph?.may_edit && (
              <Button variant="primary" busy={store.isPending} disabled={content.series.length === 0 || same(content, graph.content)} onClick={() => store.mutate(graph)}>
                Save
              </Button>
            )}
          </>
        }
      />
      <div className="grid flex-1 items-start gap-4 xl:grid-cols-[19rem_minmax(0,1fr)]">
        <section aria-label="What to show" className="flex flex-col gap-3 rounded-xl border border-line bg-surface p-4 max-xl:max-h-96 xl:sticky xl:top-0 xl:h-[calc(100dvh-11.5rem)]">
          {content.series.length > 0 && (
            <div className="grid gap-1.5 border-b border-line pb-3">
              <h2 className="text-xs font-medium text-muted">In the graph</h2>
              <ul className="grid max-h-44 gap-0.5 overflow-y-auto" aria-label="Values in the graph">
                {names.data
                  ?.filter((v) => content.series.includes(v.id))
                  .sort((a, b) => content.series.indexOf(a.id) - content.series.indexOf(b.id))
                  .map((v) => (
                    <li key={v.id} className="flex items-center gap-2.5 text-sm">
                      <span className={cx('h-2.5 w-2.5 shrink-0 rounded-sm bg-current', COLORS[place(v.id)])} aria-hidden />
                      <span className="min-w-0 flex-1 truncate" title={`${v.host} ${valueName(v)}`}>
                        {valueName(v)} <span className="text-xs text-muted">{v.host}</span>
                      </span>
                      <button type="button" aria-label={`Remove ${v.host} ${valueName(v)}`} className="text-muted hover:text-fg" onClick={() => change({ series: content.series.filter((id) => id !== v.id) })}>
                        ✕
                      </button>
                    </li>
                  ))}
              </ul>
              {missing > 0 && (
                <p className="text-sm text-muted">
                  {missing === 1 ? 'One value is' : `${missing} values are`} gone, or on a host you may not see.
                </p>
              )}
            </div>
          )}
          {view.host === null ? (
            <DeviceList onPick={(h) => show({ host: h.id }, false)} />
          ) : (
            <>
              <div className="flex items-center gap-2">
                <button type="button" aria-label="All devices" title="All devices" className="rounded-md px-2 py-1 text-brand hover:bg-raised" onClick={() => show({ host: null }, false)}>
                  ‹
                </button>
                <button type="button" className="min-w-0 truncate font-semibold hover:underline" title="All its graphs" onClick={() => show({ saved: null, content: { ...EMPTY, hours: content.hours } }, false)}>
                  {host?.name ?? ''}
                </button>
              </div>
              <BrowseList
                key={view.host}
                host={view.host}
                series={content.series}
                onShow={(v) => show({ content: { ...content, series: v.map((x) => x.id) } }, content.series.length > 0)}
                onAdd={(v) => change({ series: [...new Set([...content.series, ...v.map((x) => x.id)])] })}
              />
            </>
          )}
        </section>
        <section aria-label="Graph" className={cx('min-h-96 min-w-0', (content.series.length > 0 || view.host === null) && 'rounded-xl border border-line bg-surface p-5')}>
          {content.series.length === 0 && view.host !== null ? (
            <GraphsTab key={view.host} host={view.host} device compact />
          ) : content.series.length === 0 ? (
            <Start saved={saved} onOpen={(g) => setParams({ graph: String(g.id) })} />
          ) : (
            <>
              <div className="mb-4 flex flex-wrap items-center gap-x-6 gap-y-3">
                <div className="flex flex-wrap items-center gap-2">
                  <SpanPicker spans={LONG_SPANS} hours={view.between ? null : content.hours} onChange={(hours) => show({ between: null, content: { ...content, hours } })} />
                  <Between key={`${from} ${to}`} from={from} to={to} on={view.between !== null} onPick={(between) => show({ between }, false)} />
                  {view.between && <Button size="sm" onClick={() => show({ between: null })}>Zoom out</Button>}
                </div>
                <div className="ml-auto">
                  <LookMenu view={view} onShow={show} />
                </div>
              </div>
              {data.isError ? (
                <ErrorState error={data.error} what="the graph" onRetry={() => void data.refetch()} />
              ) : !data.data ? (
                <div className="h-80 animate-pulse rounded bg-raised" />
              ) : !drawn ? (
                <p className="flex h-80 items-center justify-center text-sm text-muted">Nothing measured in this time.</p>
              ) : (
                <div ref={charts} className={cx('grid gap-6 bg-surface', data.isPlaceholderData && 'opacity-60')}>
                  {units.map((unit) => {
                    const of = lines.filter((l) => l.unit === unit)
                    return (
                      <Chart
                        key={unit}
                        title={title}
                        lines={of}
                        colors={of.map((l) => place(l.id))}
                        from={data.data.from}
                        to={data.data.to}
                        step={step}
                        spans={view.spans ? data.data.spans : []}
                        before={view.compare && old.data ? { lines: old.data.lines, from: old.data.from } : undefined}
                        draw={content.draw}
                        fit={content.fit}
                        stack={content.stack && of.length > 1}
                        sum={content.total}
                        height={units.length > 1 ? 240 : 400}
                        onZoom={(a, b) => show({ between: [a, b] }, false)}
                      />
                    )
                  })}
                  <Numbers lines={lines} place={place} />
                </div>
              )}
            </>
          )}
        </section>
      </div>
      {(dialog === 'save' || dialog === 'rename') && (
        <SaveDialog
          content={dialog === 'rename' && graph ? graph.content : content}
          graph={dialog === 'rename' ? graph : undefined}
          onClose={() => setDialog(null)}
          onSaved={(g) => {
            setDialog(null)
            toast.push({ kind: 'success', title: `Saved ${g.name}` })
            if (dialog === 'save') setParams({ graph: String(g.id) })
          }}
        />
      )}
      {dialog === 'delete' && graph && (
        <Confirm title="Delete graph" action="Delete" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate(graph)} onClose={() => setDialog(null)}>
          Delete {graph.name}? {graph.shared ? 'Nobody can open it any more. ' : ''}What was measured stays.
        </Confirm>
      )}
    </div>
  )
}

function Start({ saved, onOpen }: { saved: SavedGraph[]; onOpen: (g: SavedGraph) => void }) {
  if (saved.length === 0) return <EmptyState title="Pick a device">Its most useful graphs show here right away.</EmptyState>
  return (
    <div className="grid gap-3">
      <h2 className="font-semibold">Saved graphs</h2>
      <ul className="divide-y divide-line/60" aria-label="Saved graphs">
        {saved.map((g) => (
          <li key={g.id} className="flex flex-wrap items-baseline gap-x-4 py-2 text-sm">
            <button type="button" className="text-left font-medium text-brand hover:underline" onClick={() => onOpen(g)}>
              {g.name}
            </button>
            <span className="text-muted">{g.mine ? (g.shared ? 'Shared by you' : 'Only you see it') : `Shared by ${g.owner}`}</span>
          </li>
        ))}
      </ul>
    </div>
  )
}

function LookMenu({ view, onShow }: { view: View; onShow: (next: Partial<View>) => void }) {
  const { content } = view
  const onChange = (next: Partial<GraphContent>) => onShow({ content: { ...content, ...next } })
  return (
    <Popover label="Look" title="How it is drawn">
      {() => (
        <div className="grid gap-3">
          <Select
            label="Draw as"
            value={content.draw}
            onChange={(e) => onChange({ draw: e.target.value === 'area' ? 'area' : 'line' })}
            options={[
              { value: 'line', label: 'Lines' },
              { value: 'area', label: 'Filled lines' },
            ]}
          />
          <Select
            label="Left axis"
            value={content.fit ? 'fit' : 'zero'}
            disabled={content.stack}
            onChange={(e) => onChange({ fit: e.target.value === 'fit' })}
            options={[
              { value: 'zero', label: 'From 0' },
              { value: 'fit', label: 'From the lowest value' },
            ]}
          />
          <Checkbox label="Stack the values" checked={content.stack} onChange={(e) => onChange({ stack: e.target.checked })} />
          {/* The top of a stack is the total. */}
          <Checkbox label="Show the total" checked={content.total && !content.stack} disabled={content.stack} onChange={(e) => onChange({ total: e.target.checked })} />
          <Checkbox label="Show problems and downtime" checked={view.spans} onChange={(e) => onShow({ spans: e.target.checked })} />
          <Checkbox label="Compare with the time before" checked={view.compare && !content.stack} disabled={content.stack} onChange={(e) => onShow({ compare: e.target.checked })} />
        </div>
      )}
    </Popover>
  )
}

const ITEM = 'w-full rounded-md px-3 py-2 text-left text-sm hover:bg-raised'

function Menu({ label, items }: { label: string; items: Array<{ label: string; run: () => void }> }) {
  return (
    <Popover label={label} title={label}>
      {(close) => (
        <ul>
          {items.map((i) => (
            <li key={i.label}>
              <button
                type="button"
                className={ITEM}
                onClick={() => {
                  close()
                  i.run()
                }}
              >
                {i.label}
              </button>
            </li>
          ))}
        </ul>
      )}
    </Popover>
  )
}

function OpenMenu({ saved, onOpen }: { saved: SavedGraph[]; onOpen: (g: SavedGraph | null) => void }) {
  return <Menu label="Open" items={[{ label: 'New graph', run: () => onOpen(null) }, ...saved.map((g) => ({ label: g.name, run: () => onOpen(g) }))]} />
}

/** From one moment to another, typed in. */
function Between({ from, to, on, onPick }: { from: number; to: number; on: boolean; onPick: (between: [number, number]) => void }) {
  const zone = useTimeZone()
  const [start, setStart] = useState(toZoned(new Date(from * 1000).toISOString(), zone))
  const [end, setEnd] = useState(toZoned(new Date(to * 1000).toISOString(), zone))
  const seconds = (text: string) => {
    const iso = fromZoned(text, zone)
    return iso === null ? null : Date.parse(iso) / 1000
  }
  const [a, b] = [seconds(start), seconds(end)]
  const ok = a !== null && b !== null && b > a && b - a <= 9600 * 3600
  const label = on ? `${formatTime(new Date(from * 1000), zone)} to ${formatTime(new Date(to * 1000), zone)}` : 'Custom'
  return (
    <Popover label={label} title="From one time to another" align="left">
      {(close) => (
        <form
          className="space-y-3"
          onSubmit={(e) => {
            e.preventDefault()
            if (!ok) return
            close()
            onPick([a, b])
          }}
        >
          <TextInput type="datetime-local" label="From" required value={start} onChange={(e) => setStart(e.target.value)} />
          <TextInput type="datetime-local" label="To" required value={end} onChange={(e) => setEnd(e.target.value)} error={ok || a === null || b === null ? undefined : 'After the start, at most 400 days later.'} />
          <Button type="submit" variant="primary" disabled={!ok}>
            Show
          </Button>
        </form>
      )}
    </Popover>
  )
}

/** The numbers behind the lines, which is the legend too. */
function Numbers({ lines, place }: { lines: GraphLine[]; place: (id: number) => number }) {
  const show = (v: number | null | undefined, unit: string) => (v == null ? '—' : formatValue(v, unit))
  return (
    <div className="overflow-x-auto">
      <table className="w-full text-sm" aria-label="Values">
        <thead className="text-xs text-muted">
          <tr className="border-b border-line">
            {['Value', 'Last', 'Lowest', 'Average', 'Highest', '95th percentile'].map((h, i) => (
              <th key={h} scope="col" className={cx('py-2 font-medium', i ? 'pl-4 text-right' : 'text-left')}>
                {h}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {lines.map((l) => {
            const name = `${l.host} ${valueName(l)}`
            return (
              <tr key={l.id} className="border-b border-line/60 last:border-0">
                <td className="py-2">
                  <span className="flex items-center gap-3">
                    <span data-entry={name} className={cx('h-3 w-3 shrink-0 rounded-sm bg-current', COLORS[place(l.id)])} aria-hidden />
                    {name}
                  </span>
                </td>
                {[l.points[l.points.length - 1]?.[1], l.low, l.average, l.high, l.p95].map((v, i) => (
                  <td key={i} className="whitespace-nowrap py-2 pl-4 text-right tabular-nums">
                    {show(v, l.unit)}
                  </td>
                ))}
              </tr>
            )
          })}
        </tbody>
      </table>
    </div>
  )
}

