import { expect, it } from 'vitest'
import { troubled, type VpnTunnel } from './tunnels'
import { area } from './watching'

const tunnel = (more: Partial<VpnTunnel>): VpnTunnel => ({ name: 'a', state: 'up', says: 'Up', gateway: null, peer: null, networks: [], bps_in: null, bps_out: null, service_id: 1, service_state: 'enabled', since: null, traffic: [], ...more })

it('counts only tunnels that somebody watches', () => {
  expect(troubled([tunnel({}), tunnel({ state: 'down' }), tunnel({ state: 'partly' }), tunnel({ state: 'down', service_id: null, service_state: null }), tunnel({ state: 'down', service_state: 'disabled' })])).toBe(2)
})

it('draws traffic from zero up', () => {
  expect(area([[0, 0], [10, 50], [20, 100]], 100, 10)).toEqual({ line: 'M0.0 10.0L50.0 5.0L100.0 0.0', fill: 'M0.0 10.0L50.0 5.0L100.0 0.0L100 10L0 10Z' })
  expect(area([[0, 0], [10, 0]], 100, 10)).toBeNull()
  expect(area([[0, 5]], 100, 10)).toBeNull()
})
