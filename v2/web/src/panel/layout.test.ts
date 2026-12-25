import { describe, expect, it } from 'vitest'
import type { Port } from '../devices/ports'
import { fitOf, groupsOf, panelOf, type Block, type PanelDevice, type PortGroup } from './layout'

const port = (id: number, name: string, more: Partial<Port> = {}): Port => ({
  id, name, long_name: '', description: '', kind: 'physical', number: id, gone: false, mac: null, speed_bps: 1e9, duplex: 'full',
  vlan: null, tagged_vlans: '', admin_status: 'up', down_since: null, oper_status: 'down', bundle: null, role: 'access', role_reason: '', role_set: false, service_id: null, values: {}, poe: null, read_at: null, ...more,
})
const ports = (from: number, to: number, name: (n: number) => string, more?: Partial<Port>) => Array.from({ length: to - from + 1 }, (_, i) => port(from + i, name(from + i), more))
const only = (list: Port[], d: Partial<PanelDevice> = {}) => {
  const [unit, ...others] = panelOf(list, { model: null, description: null, ...d })
  expect(others).toEqual([])
  if (!unit) throw new Error('nothing drawn')
  return unit
}
const top = (b?: Block) => b?.top.map((p) => p.number)
const bottom = (b?: Block) => b?.bottom.map((p) => p.number)
const usw = [...ports(1, 48, (n) => `Port ${n}`), ...ports(49, 52, (n) => `SFP+ ${n - 48}`, { long_name: 'SFP+' }).map((p) => ({ ...p, name: `0/${p.id}` }))]

describe('by the names of the ports', () => {
  it('puts copper in twelves and modules at the right', () => {
    const u = only(usw)
    expect(u.blocks.map((b) => [b.sfp, b.top.length + b.bottom.length])).toEqual([[false, 12], [false, 12], [false, 12], [false, 12], [true, 4]])
    expect(top(u.blocks[0])).toEqual([1, 3, 5, 7, 9, 11])
    expect(bottom(u.blocks[4])).toEqual([50, 52])
  })
  it('keeps eight ports in one row', () => {
    const u = only(ports(1, 8, (n) => `0/${n}`))
    expect(u.blocks).toHaveLength(1)
    expect(u.blocks[0]?.rows).toBe(1)
  })
  it('leaves out what has no connector and what is gone', () => {
    const u = only([...ports(1, 8, (n) => `0/${n}`), port(9, 'vlan10', { kind: 'virtual' }), port(10, '0/9', { gone: true })])
    expect(u.main.size).toBe(8)
    expect(panelOf([], { model: null, description: null })).toEqual([])
  })
  it('draws each switch of a stack, without the management port', () => {
    const units = panelOf([...ports(1, 24, (n) => `Gi1/0/${n}`), ...ports(101, 124, (n) => `Gi2/0/${n - 100}`), port(200, 'Fa0')], { model: null, description: null })
    expect(units.map((u) => [u.label, u.main.size])).toEqual([['Switch 1', 24], ['Switch 2', 24]])
  })
  it('draws one cage for two ports that share it', () => {
    const u = only([
      ...ports(1, 12, (n) => `Gi1/0/${n}`), ...ports(21, 24, (n) => `Gi1/1/${n - 20}`).map((p) => (p.id === 22 ? { ...p, oper_status: 'up' } : p)),
      ...ports(25, 28, (n) => `Te1/1/${n - 24}`, { speed_bps: 1e10 }), port(40, 'Gi0/0'),
    ], { model: 'WS-C3850-12S-S' })
    expect(u.blocks.map((b) => [b.label, b.sfp, b.rows])).toEqual([[undefined, true, 1], ['Module 1', true, 1]])
    expect(u.blocks[1]?.top.map((p) => p.port.id)).toEqual([25, 22, 27, 28])
  })
  it('writes names where numbers repeat', () => {
    const u = only([port(1, 'wan1'), port(2, 'wan2'), port(3, 'port1')])
    expect(u.numbered).toBe(false)
    expect(u.blocks[0]?.top.map((p) => p.text)).toEqual(['wan1', 'port1', 'wan2'])
  })
})

describe('by the model', () => {
  const xg = ports(1, 16, (n) => `0/${n}`, { long_name: '10G - Level' })
  it('knows models whose ports do not say it', () => {
    const u = only(xg, { model: 'UBNT-ES16XG' })
    expect(u.blocks.map((b) => [b.sfp, b.rows, b.top.length])).toEqual([[true, 2, 6], [false, 1, 4]])
    expect(u.drawing).toBe('es-16-xg')
  })
  it('takes the saved layout first, if it has every port once', () => {
    const saved: PortGroup[] = [{ first: 1, last: 16, kind: 'rj45', rows: 2, across: true }]
    expect(top(only(xg, { model: 'UBNT-ES16XG', saved }).blocks[0])).toEqual([1, 2, 3, 4, 5, 6, 7, 8])
    expect(only(xg, { model: 'UBNT-ES16XG', saved: [{ first: 1, last: 12, kind: 'rj45', rows: 2 }] }).blocks).toHaveLength(2)
  })
  it('counts the ports of a UniFi console from one', () => {
    const u = only(ports(0, 10, (n) => `eth${n}`), { model: 'UDM-SE', description: 'Ubiquiti UniFi UDM-SE 5.1.33 Linux 5.4' })
    expect(u.drawing).toBe('udm-se')
    expect(u.main.get(9)?.name).toBe('eth8')
    expect(u.blocks.map((b) => b.top.length + b.bottom.length)).toEqual([8, 1, 2])
  })
  it('draws only what has exactly these ports', () => {
    const es = { model: 'UBNT-ES24', description: 'EdgeSwitch 24 500W, 1.12.2, Linux 3.6.5' }
    expect(only(ports(1, 26, (n) => `0/${n}`), es).drawing).toBe('es-24-500w')
    expect(only(ports(1, 25, (n) => `0/${n}`), es).drawing).toBeUndefined()
    const cisco = { model: 'WS-C4500X-16', description: null }
    const own = ports(1, 16, (n) => `Te1/1/${n}`)
    expect(only(own, cisco).drawing).toBe('c4500x-16')
    expect(only([...own, ...ports(21, 28, (n) => `Te1/2/${n - 20}`)], cisco).drawing).toBe('c4500x-16')
    expect(only([...own, ...ports(21, 24, (n) => `Te1/2/${n - 20}`)], cisco).drawing).toBeUndefined()
  })
})

describe('groups', () => {
  it('start from what is drawn', () => {
    const groups = groupsOf(only(usw))
    expect(groups.map((g) => [g.first, g.last, g.kind, g.rows])).toEqual([[1, 12, 'rj45', 2], [13, 24, 'rj45', 2], [25, 36, 'rj45', 2], [37, 48, 'rj45', 2], [49, 52, 'sfp', 2]])
    const across: PortGroup[] = [{ first: 1, last: 8, kind: 'rj45', rows: 2, across: true }]
    expect(groupsOf(only(ports(1, 8, (n) => `0/${n}`), { saved: across }))).toEqual(across)
  })
  it('say what is missing and what is too much', () => {
    expect(fitOf([{ first: 1, last: 4, kind: 'rj45', rows: 1 }, { first: 4, last: 5, kind: 'sfp', rows: 1 }], [1, 2, 3, 4, 5, 6])).toEqual({ missing: [6], extra: [4] })
    expect(fitOf([{ first: NaN, last: 4, kind: 'rj45', rows: 1 }], [1])).toEqual({ missing: [1], extra: [] })
  })
})
