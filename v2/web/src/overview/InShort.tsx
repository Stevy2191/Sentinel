import { useState, type ReactNode } from 'react'
import { Link } from 'react-router'
import { quietLine } from '../feedback/fun'
import { SiteFilter } from '../list/Filters'
import { useFun } from '../prefs/prefs'
import { HOST_STATES, SERVICE_STATES } from '../status/states'
import { Lasted } from '../time/Lasted'
import { cx } from '../ui'
import { ackText, openText, servicesText, total, verdict, type Figures, type TroubledHost } from './figures'
import { useActiveProblems, useOpenProblems } from './active'
import { BAR, hostParts, outsideParts, serviceParts, TEXT, type Part } from './parts'

/** One line that says how things are, and whether someone is needed.
 * `children` stand at its end. */
export function Headline({ f, site, children }: { f: Figures; site: string; children: ReactNode }) {
  const v = verdict(f)
  const fun = useFun()
  const [quiet] = useState(() => quietLine())
  const open = useOpenProblems(site)
  const free = useActiveProblems(site).data?.total
  const line = open !== undefined && free !== undefined ? openText(open, Math.min(open, free)) : null
  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
      <h1 className="flex min-w-0 items-center gap-3 text-2xl font-semibold">
        <span aria-hidden className={TEXT[v.tone]}>
          {v.icon}
        </span>
        {v.text}
      </h1>
      {fun && v.tone === 'ok' && open === 0 && <p className="text-sm italic text-muted">{quiet}</p>}
      {line && (
        <p className="text-sm">
          {line.before}
          <strong className="font-semibold">{line.strong}</strong>
          {line.after}{' '}
          <Link to={`/problems${site && `?folder_id=${site}`}`} className="text-brand hover:underline">
            See {open === 1 ? 'it' : 'them'}
          </Link>
        </p>
      )}
      <div className="ml-auto flex flex-wrap items-center gap-2 max-md:w-full max-md:[&>*]:flex-1">{children}</div>
    </div>
  )
}

/** Is everything all right, and if not, how much of it is not, and what? */
export function InShort({ f, site, onSite, menu }: { f: Figures; site: string; onSite: (v: string) => void; menu: ReactNode }) {
  const { hosts: h, services: s, outside: o } = f
  const at = site && `&folder_id=${site}`
  return (
    <section aria-label="In short" className="grid gap-4">
      <Headline f={f} site={site}>
        <SiteFilter value={site} onChange={onSite} />
        {menu}
      </Headline>
      <div className={cx('grid gap-4', total(o) > 0 ? 'lg:grid-cols-[5fr_6fr_3fr]' : 'lg:grid-cols-[5fr_6fr]')}>
        <Panel
          name="Hosts"
          good="up"
          parts={hostParts(h, at)}
          trouble={f.trouble.hosts}
          say={hostText}
          more={`/hosts?state=down,unreachable${h.trouble ? ',none' : ''}${at}`}
        />
        <Panel
          name="Services"
          good="OK"
          parts={serviceParts(s, at)}
          trouble={f.trouble.services}
          say={servicesText}
          more={`/services?state=critical,warning,unknown${at}`}
        />
        {total(o) > 0 && (
          <Panel
            name="Outside services"
            good="OK"
            parts={outsideParts(o)}
            trouble={f.trouble.outside}
            say={hostText}
            more="/outside"
          />
        )}
      </div>
    </section>
  )
}

const hostText = (t: TroubledHost) => (t.state === 'down' ? 'down' : t.state === 'unreachable' ? 'cannot be reached' : servicesText(t))

interface PanelProps {
  name: string
  /** What the first of the parts is called: "20 of 21 up". */
  good: string
  /** The good ones first. Each is counted once. */
  parts: Part[]
  trouble: Figures['trouble']['hosts']
  say: (t: TroubledHost) => string
  /** The list with all that are in trouble. */
  more: string
}

/** How many are fine, how the rest is divided, and the worst by name. */
function Panel({ name, good, parts, trouble, say, more }: PanelProps) {
  const shown = parts.filter((p) => p.n)
  const all = parts.reduce((n, p) => n + (p.n ?? 0), 0)
  const rest = trouble.total - trouble.items.length
  return (
    <div role="group" aria-label={name} className="min-w-0 rounded-lg bg-surface light-edge p-5">
      <h2 className="text-sm font-medium text-muted">{name}</h2>
      <p className="tabular-nums">
        <span className="text-4xl font-semibold leading-tight tracking-tight">{(parts[0]?.n ?? 0).toLocaleString('en-US')}</span>{' '}
        <span className="text-muted">
          of {all.toLocaleString('en-US')} {good}
        </span>
      </p>
      {/* The words below say the same. */}
      <div aria-hidden className="mt-3 flex h-2 gap-0.5 overflow-hidden rounded">
        {shown.length === 0 && <span className="flex-1 bg-raised" />}
        {shown.map((p) => (
          <span key={p.word} className={cx('min-w-1.5 rounded-sm', BAR[p.tone])} style={{ flexGrow: p.n, flexBasis: 0 }} />
        ))}
      </div>
      <ul aria-label={`${name} by state`} className="mt-2.5 flex flex-wrap gap-x-4 gap-y-1 text-sm">
        {shown.map((p) => (
          <li key={p.word}>
            <Link to={p.to} className="whitespace-nowrap tabular-nums text-muted hover:underline">
              <span aria-hidden className={TEXT[p.tone]}>{p.icon} </span>
              {(p.n ?? 0).toLocaleString('en-US')} {p.word}
            </Link>
          </li>
        ))}
      </ul>
      {trouble.items.length > 0 && (
        <ul aria-label={`${name} in trouble`} className="mt-3 grid gap-1.5 border-t border-line/60 pt-3 text-sm">
          {trouble.items.map((t) => (
            <Trouble key={t.host.id} of={t} text={say(t)} />
          ))}
          {rest > 0 && (
            <li>
              <Link to={more} className="text-brand hover:underline">
                +{rest.toLocaleString('en-US')} more
              </Link>
            </li>
          )}
        </ul>
      )}
    </div>
  )
}

function Trouble({ of: t, text }: { of: TroubledHost; text: string }) {
  const look = t.state === 'down' || t.state === 'unreachable' ? HOST_STATES[t.state] : SERVICE_STATES[t.state]
  const ack = ackText(t)
  return (
    <li className="flex items-baseline gap-2.5">
      <span aria-hidden className={cx('w-3 shrink-0 text-center', TEXT[look.tone])}>
        {look.icon}
      </span>
      <p className="flex min-w-0 flex-1 flex-wrap items-baseline gap-x-2 gap-y-1">
        <Link to={`/hosts/${t.host.id}`} className="min-w-0 break-words font-medium text-brand hover:underline">
          {t.host.name}
        </Link>
        <span className="text-muted">{text}</span>
        {ack && <span className="whitespace-nowrap rounded border border-line px-2 text-xs leading-5 text-muted">{ack}</span>}
      </p>
      {t.since && (
        <span className="shrink-0 text-muted">
          <Lasted from={t.since} />
        </span>
      )}
    </li>
  )
}
