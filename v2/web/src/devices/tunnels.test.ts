import { expect, it } from 'vitest'
import { troubled, type VpnTunnel } from './tunnels'
import { area } from './watching'

const tunnel = (more: Partial<VpnTunnel>): VpnTunnel => ({ name: 'a', state: 'up', says: 'Up', gateway: null, peer: null, networks: [], bps_in: null, bps_out: null, service_id: 1, service_state: 'enabled', since: null, traffic: [], ...more })

it('counts only tunnels that somebody watches', () => {
  expect(troubled([tunnel({}), tunnel({ state: 'down' }), tunnel({ state: 'partly' }), tunnel({ state: 'down', service_id: null, service_state: null }), tunnel({ state: 'down', service_state: 'disabled' })])).toBe(2)
})

it('draws a day from zero up, with room for what is missing', () => {
  const day = 86_400
  expect(area([[0, 0], [900, 50], [1800, 100]], day, 864, 10)).toEqual({ line: 'M0.0 10.0L9.0 5.0L18.0 0.0', fill: 'M0.0 10.0L9.0 5.0L18.0 0.0L18.0 10L0.0 10Z' })
  expect(area([[0, 5], [900, 5], [43_200, 5], [44_100, 5]], day, 864, 10)?.line).toBe('M0.0 0.0L9.0 0.0M432.0 0.0L441.0 0.0')
  expect(area([[0, 0], [10, 0]], day, 100, 10)).toBeNull()
})
