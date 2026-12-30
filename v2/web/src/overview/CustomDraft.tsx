import { type ReactNode } from 'react'
import { useSearchParams } from 'react-router'
import { Button, cx } from '../ui'
import { Box } from './BoxDraft'

// DRAFT for the owner to look at, not for release: pages people put together
// themselves. Nothing is saved and every number is made up.

const STYLES: Array<[string, string]> = [
  ['kinds', 'By kind'],
  ['sites', 'By site, bars'],
  ['sitetiles', 'By site, tiles'],
  ['ring', 'Ring'],
  ['number', 'Big number'],
  ['bar', 'One bar'],
  ['names', 'Names in trouble'],
  ['day', 'Last 24 hours'],
  ['week', 'Past week'],
  ['limits', 'Closest to limits'],
  ['blocks', 'Heat map'],
  ['table', 'Table by site'],
]
const TOPICS: Array<[string, number]> = [['Hosts', 12], ['Services', 12], ['Problems', 6], ['Network', 7], ['Servers', 5], ['Sites', 4], ['Outside services', 3], ['Downtime', 3], ['Clock and notes', 3]]
const SHORT: Record<string, string> = { Hosts: '496 of 500 up', Services: '3,196 of 3,212 OK' }

export function CustomDraft() {
  const [params, setParams] = useSearchParams()
  const at = params.get('custom') ?? ''
  const go = (custom: string) => setParams({ custom })
  const edit = at === 'edit'
  return (
    <div data-full className="grid gap-4">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        {edit ? (
          <h1 className="text-2xl font-semibold">Change “My overview”</h1>
        ) : (
          <h1 className="flex items-center gap-3 text-2xl font-semibold">
            <span aria-hidden className="text-crit">
              ▼
            </span>
            3 hosts are not up
          </h1>
        )}
        <p className="text-sm text-muted">{edit ? 'Drag a box to move it, or its corner to resize it.' : '3 problems need someone.'}</p>
        <div className="flex items-center gap-2 sm:ml-auto">
          {edit ? (
            <>
              <Button onClick={() => go('pick')}>Add a box</Button>
              <Button variant="ghost" onClick={() => go('mine')}>
                Cancel
              </Button>
              <Button variant="primary" onClick={() => go('mine')}>
                Save
              </Button>
            </>
          ) : (
            <>
              <button type="button" className="flex h-10 items-center gap-2 rounded-md border border-line px-3 text-sm">
                Page: <span className="font-medium">My overview</span> <span className="text-xs text-muted">▾</span>
              </button>
              <Button className="hidden lg:inline-flex" onClick={() => go('edit')}>
                Change page
              </Button>
            </>
          )}
        </div>
      </div>
      <div className={cx('relative grid grid-cols-[minmax(0,1fr)] gap-4 lg:auto-rows-[64px] lg:grid-cols-12', edit && 'rounded-lg outline-dashed outline-1 outline-offset-8 outline-line')}>
        <Tile edit={edit} name="Hosts" of="Ring" w={3} h={4}>
          <Box name="Hosts" kind="ring" className="h-full" />
        </Tile>
        <Tile edit={edit} name="Hosts" of="By site, bars" detail={SHORT.Hosts} w={4} h={4}>
          <Box name="Hosts" kind="sites" className="" />
        </Tile>
        <Tile edit={edit} name="Services" of="Closest to limits" detail={SHORT.Services} w={5} h={4}>
          <Box name="Services" kind="limits" className="" />
        </Tile>
        <Tile edit={edit} name="Services" of="By kind" detail={SHORT.Services} w={6} h={4}>
          <Box name="Services" kind="kinds" className="h-full" />
        </Tile>
        {edit ? (
          <>
            <div className="col-span-6 row-span-2 rounded-lg border-2 border-dashed border-brand/70 bg-brand/5" />
            <div className="pointer-events-none absolute z-10 h-36 w-[calc(50%-8px)] shadow-2xl shadow-black" style={{ right: 34, top: 292 }}>
              <Tile edit held name="Internet" of="Lines" detail="806 Mb/s" w={12} h={2}>
                <Internet />
              </Tile>
            </div>
          </>
        ) : (
          <Tile edit={false} name="Internet" of="Lines" detail="806 Mb/s" w={6} h={2}>
            <Internet />
          </Tile>
        )}
        <Tile edit={edit} name="Outside services" of="Names" w={6} h={2}>
          <Outside />
        </Tile>
        <Tile edit={edit} name="Active problems" of="Short list" detail="3 need someone" w={12} h={2}>
          <Worst />
        </Tile>
      </div>
      {at.startsWith('pick') && <Gallery name={at === 'pickservices' ? 'Services' : 'Hosts'} onClose={() => go('edit')} />}
    </div>
  )
}

const COLS: Record<number, string> = { 3: 'lg:col-span-3', 4: 'lg:col-span-4', 5: 'lg:col-span-5', 6: 'lg:col-span-6', 12: 'lg:col-span-12' }

function Tile({ edit, held, name, of, detail, w, h, children }: { edit: boolean; held?: boolean; name: string; of: string; detail?: string; w: number; h: number; children: ReactNode }) {
  return (
    <section className={cx('relative flex min-w-0 flex-col overflow-hidden rounded-lg bg-surface px-5 py-4', COLS[w], h === 4 ? 'lg:row-span-4' : 'lg:row-span-2', edit && 'ring-1 ring-line', held && 'h-full ring-2 ring-brand')}>
      <div className="mb-3 flex h-6 items-center gap-2 text-sm">
        {edit && (
          <svg aria-hidden viewBox="0 0 10 16" className="mr-0.5 h-4 w-2.5 text-muted" fill="currentColor">
            {[2, 8, 14].map((y) => (
              <g key={y}>
                <circle cx="2" cy={y} r="1.4" />
                <circle cx="8" cy={y} r="1.4" />
              </g>
            ))}
          </svg>
        )}
        <h2 className="whitespace-nowrap font-medium">{name}</h2>
        {detail && !edit && <span className="truncate text-muted">{detail}</span>}
        {edit && (
          <span className="ml-auto flex items-center gap-1">
            <button type="button" className="h-7 whitespace-nowrap rounded bg-raised px-2 text-[13px]">
              {of} <span className="text-xs text-muted">▾</span>
            </button>
            <button type="button" aria-label={`Remove ${name}`} className="h-7 w-7 rounded text-muted hover:bg-raised">
              ✕
            </button>
          </span>
        )}
      </div>
      <div className="min-h-0 flex-1">{children}</div>
      {edit && <span aria-hidden className="absolute bottom-1.5 right-1.5 h-3 w-3 border-b-2 border-r-2 border-muted" />}
    </section>
  )
}

function Internet() {
  const y = Array.from({ length: 60 }, (_, i) => 58 - 26 * Math.sin((i - 18) / 14) - 7 * Math.sin(i * 1.7) - 5 * Math.sin(i * 0.63))
  const path = y.map((v, i) => `${i ? 'L' : 'M'}${(i * 600) / 59} ${Math.min(76, Math.max(4, v)).toFixed(1)}`).join('')
  return (
    <svg aria-hidden viewBox="0 0 600 80" preserveAspectRatio="none" className="h-full w-full">
      <path d={`${path}V80H0Z`} fill="rgb(var(--brand) / .14)" />
      <path d={path} fill="none" stroke="rgb(var(--brand))" strokeWidth="1.6" vectorEffect="non-scaling-stroke" />
    </svg>
  )
}

function Worst() {
  return (
    <ul className="text-sm">
      {[
        ['Disaster', 'fw-hq-01', 'The VPN tunnel to Annex is down', '42 min'],
        ['High', 'sql-01', 'SQL does not answer', '3 h 10 min'],
        ['Warning', 'core-sw-02', 'Answers slowly, 148 ms', '1 h 5 min'],
      ].map(([how, host, what, since]) => (
        <li key={host} className="flex items-baseline gap-3 py-1">
          <span className={cx('w-20 shrink-0 whitespace-nowrap', how === 'Warning' ? 'text-warn' : 'text-crit')}>
            {how === 'Warning' ? '▲' : '✕'} {how}
          </span>
          <span className="shrink-0 font-medium lg:w-28">{host}</span>
          <span className="truncate text-muted">{what}</span>
          <span className="ml-auto whitespace-nowrap text-muted">{since}</span>
        </li>
      ))}
    </ul>
  )
}

function Outside() {
  return (
    <ul className="grid grid-cols-2 gap-x-8 gap-y-2 text-sm">
      {['Microsoft 365', 'Webex', 'Internet 1', 'Internet 2', 'Zoho Desk', 'Cloudflare'].map((n) => (
        <li key={n} className="flex justify-between">
          {n}
          <span className="text-muted">
            <span className="text-ok">✓</span> OK
          </span>
        </li>
      ))}
    </ul>
  )
}

function Gallery({ name, onClose }: { name: string; onClose: () => void }) {
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70">
      <div role="dialog" aria-label="Add a box" className="flex w-[1130px] flex-col rounded-xl bg-surface shadow-2xl ring-1 ring-line">
        <div className="flex items-center gap-3 px-6 pb-4 pt-5">
          <h2 className="text-lg font-semibold">Add a box</h2>
          <p className="text-sm text-muted">Choose what to show, then how it should look.</p>
          <button type="button" aria-label="Close" onClick={onClose} className="ml-auto h-8 w-8 rounded text-muted hover:bg-raised">
            ✕
          </button>
        </div>
        <div className="flex gap-6 px-6">
          <ul className="w-44 shrink-0 space-y-1 text-sm">
            {TOPICS.map(([t, n]) => (
              <li key={t} className={cx('flex justify-between rounded-md px-3 py-2', t === name ? 'bg-raised font-medium' : 'text-muted')}>
                {t} <span className="text-muted">{n}</span>
              </li>
            ))}
          </ul>
          <ul className="grid flex-1 grid-cols-3 gap-3">
            {STYLES.map(([kind, label], i) => (
              <li key={kind} className={cx('overflow-hidden rounded-lg bg-bg', i === 0 ? 'ring-2 ring-brand' : 'ring-1 ring-line/70')}>
                <div aria-hidden className="h-[144px] overflow-hidden px-3 pt-3">
                  <div className="h-[216px] w-[474px] origin-top-left scale-[.555]">
                    <Box name={name} kind={kind} className="h-full" />
                  </div>
                </div>
                <p className="flex items-center justify-between border-t border-line/60 px-3 py-2 text-sm font-medium">
                  {label}
                  {i === 0 && <span className="text-brand">✓</span>}
                </p>
              </li>
            ))}
          </ul>
        </div>
        <div className="mt-4 flex items-center justify-end gap-2 border-t border-line px-6 py-4">
          <p className="mr-auto text-sm text-muted">You can change how a box looks at any time.</p>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" onClick={onClose}>
            Add box
          </Button>
        </div>
      </div>
    </div>
  )
}
