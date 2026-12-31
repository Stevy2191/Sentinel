import type { ReactNode } from 'react'
import { uptime } from '../system/health'
import { Tile } from '../system/Tiles'
import type { HostKind } from '../host/host-kinds'
import { formatValue } from '../status/graph'
import { Time } from '../time/Time'
import { highest, powerWord, printerWord, sensorName } from './values'
import { portState, useDeviceValues, usePorts, type DeviceValue, type KnownDevice } from './ports'

/** A device at a glance: only what it says. */
export function DeviceTiles({ host, kind, device }: { host: number; kind: HostKind; device: KnownDevice }) {
  const values = useDeviceValues(host).data
  const ports = usePorts(host).data?.filter((p) => p.kind === 'physical' && !p.gone) ?? []
  const up = ports.filter((p) => portState(p) === 'up').length
  const worst = (name: string, metric: string, more?: (v: DeviceValue) => ReactNode) => {
    const v = highest(values ?? [], metric)
    if (v?.value == null) return null
    return (
      <Tile small name={name} value={formatValue(Math.round(v.value), v.unit)}>
        {more?.(v)}
        {v.high !== null && `24 h high ${formatValue(Math.round(v.high), v.unit)}`}
      </Tile>
    )
  }
  // Of a UPS.
  const of = (metric: string) => values?.find((v) => v.metric === metric && v.value !== null)
  const now = (metric: string) => formatValue(Math.round(of(metric)?.value ?? 0), of(metric)?.unit ?? '')
  const minutes = of('battery_minutes')
  const power = values?.find((v) => v.metric === 'power_source' && v.text)
  const which = (v: DeviceValue) => (v.label || v.instance ? `${sensorName(v.label || v.instance)}, ` : '')
  const state = values?.find((v) => v.metric === 'printer_state' && v.text)
  const says = state && printerWord(state.text ?? '')
  return (
    <dl className="grid gap-3 empty:hidden grid-cols-2 sm:grid-cols-3 xl:grid-flow-col xl:auto-cols-fr xl:grid-cols-none">
      {says && (
        <Tile small name="Printer" value={says.word} level={says.word === 'Ready' ? 'ok' : 'warn'}>
          {says.more}
        </Tile>
      )}
      {of('page_count') && (
        <Tile small name="Pages printed" value={(of('page_count')?.value ?? 0).toLocaleString('en-US')}>
          {''}
        </Tile>
      )}
      {power && (
        <Tile small name="Power" value={powerWord(power.text ?? '')}>
          {/^On (utility power|battery)$/.test(power.text ?? '') ? '' : power.text}
        </Tile>
      )}
      {of('battery_charge') && (
        <Tile small name="Battery" value={now('battery_charge')}>
          {''}
        </Tile>
      )}
      {minutes && (
        <Tile small name="Battery time left" value={`About ${now('battery_minutes')}`}>
          {minutes.low !== null && `24 h low ${formatValue(Math.round(minutes.low), minutes.unit)}`}
        </Tile>
      )}
      {worst('Load', 'ups_load')}
      {worst('CPU', 'cpu_pct')}
      {worst('Memory', 'memory_pct')}
      {worst('Temperature', 'temperature', which)}
      {/* The ports of a UPS or a printer are only its way onto the network. */}
      {ports.length > 1 && kind !== 'ups' && kind !== 'printer' && (
        <Tile small name="Ports up" value={String(up)}>
          of {ports.length}
        </Tile>
      )}
      {device.booted_at !== null && (
        <Tile small name="Uptime" value={uptime(Math.max(0, Date.now() / 1000 - device.booted_at))}>
          since <Time at={device.booted_at} />
        </Tile>
      )}
    </dl>
  )
}
