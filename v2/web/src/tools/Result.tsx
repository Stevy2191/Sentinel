import type { ReactNode } from 'react'
import { Link } from 'react-router'
import { Time } from '../time/Time'
import { cx } from '../ui'
import { Chip } from '../ui/Chip'
import { PingBars } from './PingBars'
import { daysLeft, ms, realLoss, serviceOn, statsOf, type Certificate, type Found, type PortFound, type Run, type RunDetails } from './tools'

type Hosts = RunDetails['hosts']

export function Result({ run, found, hosts }: { run: Run; found: Found; hosts: Hosts }) {
  const running = run.status === 'running'
  switch (found.kind) {
    case 'ping':
      return <PingResult found={found} />
    case 'path':
      return <PathResult found={found} hosts={hosts} running={running} mtr={run.tool === 'mtr'} />
    case 'dns':
      return <DnsResult found={found} running={running} />
    case 'ports':
      return <PortsResult found={found} running={running} />
    case 'certificate':
      return found.certificate ? <CertificateResult c={found.certificate} at={run.started_at} /> : running ? <Waiting>Connecting…</Waiting> : null
  }
}

const Waiting = ({ children }: { children: ReactNode }) => <p className="px-5 py-4 text-sm text-muted">{children}</p>

const percent = (v: number) => (v > 0 && v < 1 ? '<1%' : `${Math.round(v)}%`)

function Number({ label, children, bad }: { label: string; children: ReactNode; bad?: boolean }) {
  return (
    <div>
      <dt className="text-xs text-muted">{label}</dt>
      <dd className={cx('text-lg font-semibold tabular-nums', bad && 'text-crit')}>{children}</dd>
    </div>
  )
}

function PingResult({ found }: { found: Extract<Found, { kind: 'ping' }> }) {
  const s = statsOf(found.answers.map((a) => a.ms))
  return (
    <div className="grid gap-5 p-5">
      <dl className="flex flex-wrap gap-x-10 gap-y-3" aria-label="Numbers">
        <Number label="Answered">
          {s.back} of {s.sent}
          {s.sent < found.asked && <span className="ml-1.5 text-sm font-normal text-muted">{found.asked - s.sent} to go</span>}
        </Number>
        <Number label="Lost" bad={s.loss > 0}>
          {s.loss > 0 && '✕ '}
          {percent(s.loss)}
        </Number>
        <Number label="Average">{ms(s.average)}</Number>
        <Number label="Best">{ms(s.best)}</Number>
        <Number label="Worst">{ms(s.worst)}</Number>
        <Number label="Jitter">{ms(s.jitter)}</Number>
      </dl>
      <PingBars answers={found.answers} asked={found.asked} />
      {s.sent === found.asked && s.back === 0 && <p className="text-sm text-muted">A firewall may drop pings even when the host is up. A port check says more then.</p>}
    </div>
  )
}

const HEAD = 'sticky top-0 border-b border-line bg-raised px-3 py-2.5 font-medium text-muted first:pl-5 last:pr-5'
const CELL = 'px-3 py-2 align-top first:pl-5 last:pr-5'

function PathResult({ found, hosts, running, mtr }: { found: Extract<Found, { kind: 'path' }>; hosts: Hosts; running: boolean; mtr: boolean }) {
  const { steps, names } = found
  if (steps.length === 0) return running ? <Waiting>Following the path…</Waiting> : <Waiting>Nothing on the way answered.</Waiting>
  const heads = mtr ? ['Lost', 'Sent', 'Last', 'Best', 'Average', 'Worst', 'Jitter'] : ['First', 'Second', 'Third']
  return (
    <>
      <table aria-label="Steps" className="w-full text-sm">
        <thead className="text-left">
          <tr>
            <th scope="col" className={cx(HEAD, 'w-12')}>
              #
            </th>
            <th scope="col" className={HEAD}>
              Who answered
            </th>
            {heads.map((h) => (
              <th key={h} scope="col" className={cx(HEAD, 'text-right')}>
                {h}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {steps.map((step, i) => {
            const s = statsOf(step.times_ms)
            const lost = s.loss > 0 && s.back > 0 && realLoss(steps, i)
            return (
              <tr key={step.number} className="border-b border-line/60 last:border-0">
                <td className={cx(CELL, 'tabular-nums text-muted')}>{step.number}</td>
                <td className={CELL}>
                  {step.addresses.length === 0 && <span className="text-muted">No answer</span>}
                  {step.addresses.map((a) => (
                    <div key={a} className="break-words">
                      <span className="font-mono text-[13px]">{a}</span>{' '}
                      {hosts[a] ? (
                        <Link to={`/hosts/${hosts[a].id}`} className="font-medium text-brand hover:underline">
                          {hosts[a].name}
                        </Link>
                      ) : (
                        <span className="text-muted">{names[a]}</span>
                      )}
                    </div>
                  ))}
                </td>
                {mtr ? (
                  <>
                    <td className={cx(CELL, 'text-right tabular-nums', lost ? 'font-medium text-crit' : s.loss > 0 && 'text-muted')}>
                      {lost && '✕ '}
                      {percent(s.loss)}
                    </td>
                    {[String(s.sent), ms(s.last), ms(s.best), ms(s.average), ms(s.worst), ms(s.jitter)].map((v, n) => (
                      <td key={n} className={cx(CELL, 'whitespace-nowrap text-right tabular-nums')}>
                        {v}
                      </td>
                    ))}
                  </>
                ) : (
                  [0, 1, 2].map((n) => (
                    <td key={n} className={cx(CELL, 'whitespace-nowrap text-right tabular-nums')}>
                      {ms(step.times_ms[n])}
                    </td>
                  ))
                )}
              </tr>
            )
          })}
        </tbody>
      </table>
      <p className="border-t border-line px-5 py-3 text-sm text-muted">
        {running ? (mtr ? `Round ${found.rounds} of ${found.asked}` : 'Following the path…') : !found.reached ? 'The target did not answer. A firewall may drop these packets, so the way may go on; try the other kind under With.' : mtr ? 'Loss at one step alone is harmless: many routers answer only some of these packets, and pass on all others.' : 'Reached.'}
      </p>
    </>
  )
}

function DnsResult({ found, running }: { found: Extract<Found, { kind: 'dns' }>; running: boolean }) {
  if (found.answers.length === 0) return running ? <Waiting>Asking…</Waiting> : null
  return (
    <div className="p-5 text-sm">
      <ul aria-label="Answers" className="grid gap-1.5 font-mono text-[13px]">
        {found.answers.map((a, i) => (
          <li key={i} className="break-all">
            {a}
          </li>
        ))}
      </ul>
      <p className="mt-4 text-muted">
        {found.name}, answered in {ms(found.ms)}
      </p>
    </div>
  )
}

const PORT = { open: ['ok', '✓ Open'], closed: ['plain', '✕ Closed'], silent: ['warn', '? No answer'] } as const

function PortsResult({ found, running }: { found: Extract<Found, { kind: 'ports' }>; running: boolean }) {
  const of = (state: PortFound['state']) => found.ports.filter((p) => p.state === state)
  const [open, closed, silent] = [of('open'), of('closed'), of('silent')]
  // Of a few, each one is worth a line.
  const rows = found.asked <= 20 ? found.ports : open
  return (
    <>
      {rows.length > 0 && (
        <table aria-label="Ports" className="w-full text-sm">
          <thead className="text-left">
            <tr>
              {['Port', 'State', 'Usually', 'Time to connect'].map((h) => (
                <th key={h} scope="col" className={HEAD}>
                  {h}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((p) => (
              <tr key={p.port} className="border-b border-line/60">
                <td className={cx(CELL, 'tabular-nums')}>{p.port}</td>
                <td className={CELL}>
                  <Chip kind={PORT[p.state][0]}>{PORT[p.state][1]}</Chip>
                </td>
                <td className={CELL}>{serviceOn(p.port) || '—'}</td>
                <td className={cx(CELL, 'tabular-nums')}>{ms(p.ms)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <p className="px-5 py-3 text-sm text-muted">
        {running ? `${found.ports.length} of ${found.asked} asked. ` : ''}
        {open.length} open, {closed.length} closed, {silent.length} without an answer
        {silent.length > 0 && !running && ' (a firewall drops the packets, or there is nothing at this address)'}.
      </p>
    </>
  )
}

function CertificateResult({ c, at }: { c: Certificate; at: number }) {
  const left = daysLeft(c.not_after, at)
  const rows: Array<[string, ReactNode]> = [
    ['For', c.subject],
    ['Names', c.names.join(', ')],
    ['Signed by', c.issuer],
    ['From', <Time key="f" at={c.not_before} />],
    [
      'Until',
      <span key="u">
        <Time at={c.not_after} /> <span className={left < 0 ? 'text-crit' : left < 21 ? 'text-warn' : 'text-muted'}>{left < 0 ? '✕ expired' : `${left < 21 ? '▲ ' : ''}${left} days left`}</span>
      </span>,
    ],
    ['Key', `${c.key}, ${c.signature}`],
    ['Weak', c.weak.length > 0 && <span className="text-warn">▲ {c.weak.join(', ')}</span>],
    ['Connection', `${c.protocol}, ready in ${c.ms} ms`],
    ['Certificates sent', c.sent === 1 ? '1 (without the ones that signed it)' : c.sent],
  ]
  return (
    <div className="grid gap-4 p-5 text-sm">
      <p className="flex flex-wrap items-center gap-2">
        {c.problem ? <Chip kind="crit">✕ Not trusted</Chip> : <Chip kind="ok">✓ Trusted</Chip>}
        {c.problem ?? `It is good for ${c.name}.`}
      </p>
      <dl className="grid grid-cols-[auto_1fr] gap-x-8 gap-y-2">
        {rows
          .filter(([, v]) => v)
          .map(([k, v]) => (
            <div key={k} className="contents">
              <dt className="text-muted">{k}</dt>
              <dd className="min-w-0 break-words">{v}</dd>
            </div>
          ))}
      </dl>
    </div>
  )
}
