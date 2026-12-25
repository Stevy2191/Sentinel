import type { ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { Sparkline } from '../status/Sparkline'
import type { GraphData } from '../status/types'
import { cx } from '../ui'
import { bytes, checkRate, count, fullness, lag, usedPct, type SystemHealth } from './health'

const LEVEL = { ok: '', warn: 'text-warn', crit: 'text-crit' }

interface TileProps {
  /** For a page with much below it. */
  small?: boolean
  name: string
  value: string
  level?: keyof typeof LEVEL
  graph?: ReactNode
  children: ReactNode
}

/** One number about Sentinel, inside a `dl`. */
export function Tile({ name, value, level = 'ok', small, graph, children }: TileProps) {
  return (
    <div className={cx('min-w-0 rounded-xl border border-line bg-surface', small ? 'px-4 py-3' : 'p-5')}>
      <dt className="text-sm text-muted">{name}</dt>
      <dd>
        <span className={cx('block font-semibold tabular-nums', small ? 'text-xl' : 'text-3xl', LEVEL[level])}>
          {level !== 'ok' && <span aria-hidden>▲ </span>}
          {value}
        </span>
        <span className="text-sm text-muted">{children}</span>
        {graph}
      </dd>
    </div>
  )
}

/** The machine: CPU, memory and disk, with their last 24 hours. */
export function MachineTiles({ h }: { h: SystemHealth }) {
  const past = useQuery({ queryKey: ['system-health', 'history'], queryFn: ({ signal }) => api<GraphData>('GET', '/system/health/history', undefined, signal), refetchInterval: 300_000 })
  const { cpu_pct: cpu, cpus, load_1m: load, memory, disk } = h.machine
  const line = (metric: string, name: string) => {
    const s = past.data?.series.find((x) => x.metric === metric)
    return past.data && s && s.points.length > 1 ? <Sparkline points={s.points} from={past.data.from} to={past.data.to} name={`${name}, last 24 hours`} /> : null
  }
  return (
    <>
      <Tile name="CPU" value={cpu === null ? '…' : `${Math.round(cpu)}%`} graph={line('cpu_pct', 'CPU')}>
        {cpu === null ? 'Known after two minutes' : [cpus !== null && count(cpus, 'core'), load !== null && `load ${load.toFixed(2)}`].filter(Boolean).join(', ')}
      </Tile>
      <Tile name="Memory" value={memory ? `${Math.round(usedPct(memory))}%` : 'Not known'} level={memory ? fullness(usedPct(memory), 90) : 'ok'} graph={line('memory_pct', 'Memory')}>
        {memory && `${bytes(memory.free_bytes)} free of ${bytes(memory.total_bytes)}`}
      </Tile>
      <Tile name="Disk" value={disk ? `${Math.round(usedPct(disk))}%` : 'Not known'} level={disk ? fullness(usedPct(disk), 80, 90) : 'ok'} graph={line('disk_used_pct', 'Disk')}>
        {disk && `${bytes(disk.free_bytes)} free of ${bytes(disk.total_bytes)}`}
      </Tile>
    </>
  )
}

/** The checks: how many, and whether they run on time. */
export function CheckTiles({ h }: { h: SystemHealth }) {
  const checks = checkRate(h.checks_per_second)
  return (
    <>
      <Tile name={checks.name} value={checks.value}>
        {count(h.monitored.services, 'service')} on {count(h.monitored.hosts, 'host')}
      </Tile>
      <Tile name="Checks start late by" value={h.poll_lag ? lag(h.poll_lag.p95_ms) : 'Off'}>
        {h.poll_lag ? `95 of 100 are quicker; the latest was ${lag(h.poll_lag.max_ms)}` : 'Checks are turned off'}
      </Tile>
    </>
  )
}

export function DatabaseTile({ h }: { h: SystemHealth }) {
  return (
    <Tile name="Database" value={bytes(h.storage.database_bytes)}>
      {h.storage.growth_per_day === null ? 'Growth shows after a day' : `${h.storage.growth_per_day < 0 ? '' : '+'}${bytes(h.storage.growth_per_day)} in the last day`}
    </Tile>
  )
}
