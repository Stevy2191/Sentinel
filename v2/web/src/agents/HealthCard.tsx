import { Fragment, useState } from 'react'
import { Link } from 'react-router'
import { bytes } from '../system/health'
import type { ServiceStatus } from '../status/types'
import { Card, cx } from '../ui'
import { CopyLine } from './CopyLine'
import { agoText, healthText, healthTone, poweredText, type HealthyDisk, type LookedAt } from './disk-health'

const TONE = { bad: ['✕ ', 'text-crit'], warn: ['▲ ', 'text-warn'], ok: ['✓ ', 'text-ok'], none: ['', 'text-muted'] } as const

interface HealthCardProps {
  disks: HealthyDisk[]
  looked: LookedAt
  /** The check that watches one. */
  check: (name: string) => ServiceStatus | undefined
}

/** What the disks of a server say about themselves (S.M.A.R.T.). */
export function HealthCard({ disks, looked, check }: HealthCardProps) {
  // Those that need somebody are open until they are closed.
  const [turned, setTurned] = useState<Record<string, boolean>>({})
  if (disks.length === 0 && !looked.failed) return null
  const isOpen = (d: HealthyDisk) => turned[d.name] ?? ['bad', 'warn'].includes(healthTone(d))
  return (
    <Card title="Disk health" detail={`what the disks say about themselves (S.M.A.R.T.)${looked.ago === null ? '' : ` · read ${agoText(looked.ago)}`}`}>
      {looked.missing ? (
        <div className="mb-3 space-y-2 text-sm">
          <p>Sentinel needs the free tool smartmontools on this server to ask the disks. Install it with the server&rsquo;s package manager, on Debian, Ubuntu and Proxmox so:</p>
          <CopyLine text="sudo apt install smartmontools" />
          <p className="text-muted">The disks show here within an hour.</p>
        </div>
      ) : (
        looked.failed && <p className="mb-3 text-sm text-warn">▲ The disks could not be asked: {looked.failed}</p>
      )}
      {disks.length > 0 && (
        <div className="overflow-x-auto">
          <table className="stack flush w-full text-sm" aria-label="Disk health">
            <thead>
              <tr className="border-b border-line text-left text-xs text-muted">
                {['Disk', 'Model', 'Health', 'Temperature', 'Wear', 'Powered on'].map((name) => (
                  <th key={name} scope="col" className="py-1.5 pr-4 font-medium">
                    {name}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {disks.map((d) => {
                const [open, watched] = [isOpen(d), check(d.name)]
                const [mark, color] = TONE[healthTone(d)]
                return (
                  <Fragment key={d.name}>
                    <tr className={cx(!open && 'border-b border-line/60 last:border-0')}>
                      <th scope="row" className="whitespace-nowrap py-2 pr-4 text-left font-mono text-xs font-normal">
                        <button type="button" aria-expanded={open} aria-label={`More about ${d.name}`} onClick={() => setTurned({ ...turned, [d.name]: !open })} className="mr-1 w-5 text-muted hover:text-fg">
                          {open ? '▾' : '▸'}
                        </button>
                        {watched ? (
                          <Link to={`/services/${watched.id}`} className="text-brand hover:underline">
                            {d.name}
                          </Link>
                        ) : (
                          d.name
                        )}
                      </th>
                      <td data-h="Model" className="py-2 pr-4">
                        {d.model || '—'} {d.kind && <span className="text-muted">· {d.kind === 'hard disk' ? 'Hard disk' : d.kind}</span>}
                      </td>
                      <td data-h="Health" className={cx('py-2 pr-4', color)}>
                        <span aria-hidden>{mark}</span>
                        {healthText(d)}
                      </td>
                      <td data-h="Temperature" className="whitespace-nowrap py-2 pr-4 tabular-nums">
                        {d.temperature === null ? '—' : `${Math.round(d.temperature)} °C`}
                      </td>
                      <td data-h="Wear" className="whitespace-nowrap py-2 pr-4 tabular-nums">
                        {d.wear === null ? '—' : `${Math.round(d.wear)}% used`}
                      </td>
                      <td data-h="Powered on" className="whitespace-nowrap py-2 tabular-nums">
                        {d.powered === null ? '—' : poweredText(d.powered)}
                      </td>
                    </tr>
                    {open && (
                      <tr className="border-b border-line/60 last:border-0">
                        <td colSpan={6} className="pb-3 md:pl-6">
                          <More disk={d} />
                        </td>
                      </tr>
                    )}
                  </Fragment>
                )
              })}
            </tbody>
          </table>
        </div>
      )}
    </Card>
  )
}

const ADVICE: Record<string, string> = {
  failing: 'Copy what matters from it now, and replace it.',
  'bad sectors': 'The disk still works, but disks like this fail more often. Check your backup and plan a new one.',
  worn: 'An SSD often lasts longer than its maker promises, but not forever. Check your backup and plan a new one.',
  hot: 'Heat shortens the life of a disk. Look at the fans and the air around it.',
  unknown: 'Look on the server whether the disk is still there.',
}

function More({ disk: d }: { disk: HealthyDisk }) {
  const facts: Array<[string, string, boolean?]> = [
    ['Its own verdict', d.verdict === null ? '—' : d.verdict === 'passed' ? 'Passed' : 'Failed', d.verdict === 'failed'],
    ...(d.unread === null ? [] : [['Sectors it could not read', d.unread.toLocaleString('en-US'), d.unread > 0] as [string, string, boolean]]),
    ...(d.replaced === null ? [] : [['Replaced sectors', d.replaced.toLocaleString('en-US'), d.replaced > 0] as [string, string, boolean]]),
    ['Size', d.size === null ? '—' : bytes(d.size)],
    ['Serial number', d.serial || '—'],
    ['Last read', d.age === null ? 'Not yet' : agoText(d.age)],
  ]
  const advice = ADVICE[d.health]
  return (
    <div className="rounded-lg border border-line bg-bg px-4 py-3">
      {advice && (
        <p className="mb-3">
          {d.more && <strong className="font-semibold">{sentence(d)} </strong>}
          <span className="text-muted">{advice}</span>
        </p>
      )}
      {d.silent && <p className="mb-3 text-warn">▲ It did not answer the last time: {d.silent}</p>}
      <dl className="grid grid-cols-2 gap-x-6 gap-y-3 lg:grid-cols-3">
        {facts.map(([name, value, bad]) => (
          <div key={name}>
            <dt className="text-muted">{name}</dt>
            <dd className={cx('break-all font-medium', bad && 'text-warn')}>
              {bad && <span aria-hidden>▲ </span>}
              {value}
            </dd>
          </div>
        ))}
      </dl>
    </div>
  )
}

/** "8 could not be read" says little without what. */
function sentence({ health, more }: HealthyDisk): string {
  const text = health === 'bad sectors' ? more.replace(/^(\d+)/, (n) => `${n} sector${n === '1' ? '' : 's'}`) : more
  return `${text.charAt(0).toUpperCase()}${text.slice(1)}.`
}
