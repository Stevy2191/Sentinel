import type { ReactNode } from 'react'
import { ErrorState } from '../feedback/ErrorState'
import { HostFieldsCard } from '../fields/HostFieldsCard'
import { csvTable } from '../graphs/csv'
import { fileName, save } from '../graphs/export'
import type { Host } from '../host/host'
import { Time } from '../time/Time'
import { Card, STICKY_HEAD, ScrollBox, cx } from '../ui'
import { Chip } from '../ui/Chip'
import { versionText } from './devices'
import { KINDS, modelOf, useInventory, versionOf, whatChanged, type Part, type PartChange } from './inventory'
import type { KnownDevice } from './ports'

/** What a device consists of, with serial numbers, and what changed of it. */
export function InventoryTab({ host, device }: { host: Host; device: KnownDevice }) {
  const all = useInventory(host.id)
  if (!all.data && all.isError) return <ErrorState error={all.error} what="the inventory" onRetry={() => void all.refetch()} />
  if (!all.data) return <div className="h-60 animate-pulse rounded-xl bg-raised" />
  const { parts, changes } = all.data
  return (
    <div className="grid items-start gap-4 xl:grid-cols-[3fr_1fr]">
      <div className="grid min-w-0 gap-4">
        {parts.length > 0 && <Hardware host={host} parts={parts} />}
        <Changes changes={changes} />
      </div>
      <div className="grid min-w-0 gap-4">
        <About device={device} />
        <HostFieldsCard host={host.id} />
      </div>
    </div>
  )
}

const TH = 'py-2 pr-4 font-medium'
const TD = 'break-words py-2 pr-4 align-top'

function Hardware({ host, parts }: { host: Host; parts: Part[] }) {
  const here = parts.filter((p) => !p.gone_at).length
  const exportCsv = () => {
    const day = (at: number | null) => (at === null ? '' : new Date(at * 1000).toISOString().slice(0, 10))
    const table = [
      ['Part', 'Name', 'Description', 'Maker', 'Model', 'Serial number', 'Hardware', 'Firmware', 'Software', 'First seen (UTC)', 'Gone since (UTC)'],
      ...parts.map((p) => [KINDS[p.kind] ?? p.kind, p.name, p.description, p.maker, p.model, p.serial, p.hardware, p.firmware, p.version, day(p.first_seen), day(p.gone_at)].map((v) => v ?? '')),
    ]
    save(`${fileName(`${host.name} inventory`)}.csv`, new Blob([csvTable(table)], { type: 'text/csv;charset=utf-8' }))
  }
  return (
    <Card
      title="Hardware"
      detail={[here === 1 ? '1 part' : `${here} parts`, parts.length > here && `${parts.length - here} gone`].filter(Boolean).join(', ')}
      actions={
        <button type="button" className="text-brand hover:underline" onClick={exportCsv}>
          Export CSV
        </button>
      }
    >
      <ScrollBox label="Hardware">
        <table className="stack flush w-full text-sm" aria-label="Hardware">
          <thead className={STICKY_HEAD}>
            <tr>
              {['Part', 'Name', 'Model', 'Serial number', 'Version'].map((h) => (
                <th key={h} className={TH}>
                  {h}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {parts.map((p) => (
              <tr key={p.name} className={cx('border-b border-line/60 last:border-0', p.gone_at !== null && 'text-muted')}>
                <td data-h="Part" className={cx(TD, 'whitespace-nowrap')}>{KINDS[p.kind] ?? p.kind}</td>
                <td className={cx(TD, 'max-md:order-first max-md:font-medium')}>
                  {p.name}{' '}
                  {p.gone_at && (
                    <Chip kind="plain">
                      Gone since <Time at={p.gone_at} style="day" />
                    </Chip>
                  )}
                </td>
                <td data-h="Model" className={TD} title={p.description ?? undefined}>
                  {modelOf(p) || '—'}
                </td>
                <td data-h="Serial number" className={cx(TD, 'break-all')}>{p.serial || '—'}</td>
                <td data-h="Version" className={TD}>{versionOf(p) || '—'}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </ScrollBox>
    </Card>
  )
}

function Changes({ changes }: { changes: PartChange[] }) {
  // Without a field the part itself came or went.
  const side = (c: PartChange, v: string | null) => v || (c.field ? '—' : 'Not there')
  return (
    <Card title="Changes">
      {changes.length === 0 ? (
        <p className="text-sm text-muted">Nothing has changed since Sentinel first read this device.</p>
      ) : (
        <ScrollBox label="Changes">
          <table className="w-full text-sm" aria-label="Changes of the device">
            <thead className={STICKY_HEAD}>
              <tr>
                {['When', 'What', 'Before', 'After'].map((h) => (
                  <th key={h} className={TH}>
                    {h}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {changes.map((c, i) => (
                // A list that is only read, and nothing tells two alike apart.
                <tr key={i} className="border-b border-line/60 last:border-0">
                  <td className={cx(TD, 'whitespace-nowrap text-muted')}>
                    <Time at={c.at} />
                  </td>
                  <td className={TD}>{whatChanged(c)}</td>
                  <td className={cx(TD, 'text-muted')}>{side(c, c.before)}</td>
                  <td className={TD}>{side(c, c.after)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </ScrollBox>
      )}
    </Card>
  )
}

function About({ device }: { device: KnownDevice }) {
  const f = device.facts
  const rows: Array<[string, ReactNode]> = [
    ['Vendor', f.vendor],
    ['Model', f.model],
    ['Software', versionText(f)],
    ['Serial number', f.serial],
    ['Its own name', f.name],
    ['Location', f.location],
    ['Contact', f.contact],
    ['Running since', device.booted_at && <Time at={device.booted_at} />],
  ]
  return (
    <Card title="About this device">
      <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1.5 text-sm">
        {rows
          .filter(([, v]) => v)
          .map(([k, v]) => (
            <div key={k} className="contents">
              <dt className="text-muted">{k}</dt>
              <dd className="min-w-0 break-words">{v}</dd>
            </div>
          ))}
      </dl>
    </Card>
  )
}
