import type { ReactNode } from 'react'
import { uptime } from '../system/health'
import { Tile } from '../system/Tiles'
import { formatValue } from '../status/graph'
import { Time } from '../time/Time'
import { highest } from './values'
import { portState, realPorts, useDeviceValues, usePorts, type DeviceValue, type KnownDevice } from './ports'

/** A device at a glance: only what it says. */
export function DeviceTiles({ host, device }: { host: number; device: KnownDevice }) {
  const values = useDeviceValues(host).data
  const ports = realPorts(usePorts(host).data ?? []).filter((p) => !p.gone)
  const up = ports.filter((p) => portState(p) === 'up').length
  const worst = (name: string, metric: string, more?: (v: DeviceValue) => ReactNode) => {
    const v = highest(values ?? [], metric)
    if (v?.value == null) return null
    return (
      <Tile name={name} value={formatValue(Math.round(v.value), v.unit)}>
        {more?.(v)}
        {v.high !== null && `24 h high ${formatValue(Math.round(v.high), v.unit)}`}
      </Tile>
    )
  }
  const which = (v: DeviceValue) => (v.label || v.instance ? `${v.label || v.instance}, ` : '')
  return (
    <dl className="grid gap-4 empty:hidden sm:grid-cols-2 xl:grid-flow-col xl:auto-cols-fr xl:grid-cols-none">
      {worst('CPU', 'cpu_pct')}
      {worst('Memory', 'memory_pct')}
      {worst('Temperature', 'temperature', which)}
      {ports.length > 0 && (
        <Tile name="Ports up" value={String(up)}>
          of {ports.length}
        </Tile>
      )}
      {device.booted_at !== null && (
        <Tile name="Uptime" value={uptime(Math.max(0, Date.now() / 1000 - device.booted_at))}>
          since <Time at={device.booted_at} />
        </Tile>
      )}
    </dl>
  )
}
