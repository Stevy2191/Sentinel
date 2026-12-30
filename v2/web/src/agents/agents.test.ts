import { expect, test } from 'vitest'
import { byName, installCommand, isProxmox, lookOf, looksLike, matches, placeOf, reachable, reasonOf, uninstallCommand, wgetCommand, windowsCommand, withoutSudo, type Agent } from './agents'

const AGENT: Agent = {
  id: 1,
  state: 'trusted',
  reason: '',
  state_since: '',
  host: { id: 7, name: 'app-01' },
  joined: false,
  may_be: null,
  hostname: 'app-01.example.org',
  os: 'linux',
  os_name: 'Debian GNU/Linux 13 (trixie)',
  version: '2.0.0',
  address: '203.0.113.7',
  own_address: '10.20.4.11',
  addresses: [],
  token_id: 3,
  first_seen_at: '',
  last_seen_at: '',
  silent: false,
  cpu_percent: 0.2,
  memory_bytes: 16e6,
  update: 'current',
  update_failed: null,
  waiting: 0,
}

test('the command has the address and the token', () => {
  expect(installCommand('https://sentinel.example.org', 'snta_x')).toBe('curl -fsS https://sentinel.example.org/install.sh | sudo sh -s -- --token snta_x')
  expect(withoutSudo(installCommand('https://sentinel.example.org', 'snta_x'))).toBe('curl -fsS https://sentinel.example.org/install.sh | sh -s -- --token snta_x')
  expect(withoutSudo(wgetCommand('https://sentinel.example.org', 'snta_x'))).toBe('wget -qO- https://sentinel.example.org/install.sh | sh -s -- --token snta_x')
  expect(windowsCommand('https://sentinel.example.org', 'snta_x')).toMatch(/ & \(\[scriptblock\]::Create\(\(irm https:\/\/sentinel\.example\.org\/install\.ps1\)\)\) -Token snta_x$/)
})

test('Proxmox VE is known by its name or its web page', () => {
  const host = (name: string, web_link: string | null = null, urls: string[] = []) => isProxmox({ name, web_link, links: urls.map((url) => ({ url })) })
  expect([host('Proxmox 01'), host('pve-01'), host('vm-01', 'https://10.20.4.5:8006'), host('vm-01', null, ['https://vm-01.example.org:8006/'])]).toEqual([true, true, true, true])
  expect([host('files-01'), host('files-01', 'https://10.20.4.5:8443/8006')]).toEqual([false, false])
})

test('an agent needs https, except on the same machine', () => {
  expect(['https://sentinel.example.org', 'http://localhost:3101', 'http://127.0.0.1'].map(reachable)).toEqual([true, true, true])
  expect(['http://sentinel.example.org', 'http://localhost.example.org', 'http://10.20.0.5:3101'].map(reachable)).toEqual([false, false, false])
})

test('only a trusted agent can be silent', () => {
  expect(lookOf(AGENT)).toBe('reports')
  expect(lookOf({ state: 'trusted', silent: true })).toBe('silent')
  expect(lookOf({ state: 'revoked', silent: false })).toBe('revoked')
})

test('a reason of a newer server is shown as it is', () => {
  expect(reasonOf('used_token').short).toBe('Token used up')
  expect(reasonOf('odd_clock')).toEqual({ short: 'odd clock', long: '' })
})

test('an agent is found by what the list shows', () => {
  expect(['APP-01', '10.20.4', 'debian', ''].map((t) => matches(AGENT, t))).toEqual([true, true, true, true])
  expect(matches(AGENT, 'web')).toBe(false)
})

test('where a server is: its own address, and where it connects from', () => {
  expect(placeOf(AGENT)).toBe('10.20.4.11, connects from 203.0.113.7')
  expect(placeOf({ own_address: '10.20.4.11', address: '10.20.4.11' })).toBe('10.20.4.11')
  expect(placeOf({ own_address: null, address: '203.0.113.7' })).toBe('203.0.113.7')
  expect(placeOf({ own_address: null, address: null })).toBe('')
})

test('the list is in the order of the names it shows', () => {
  const named = (hostname: string, host: string | null): Agent => ({ ...AGENT, hostname, host: host === null ? null : { id: 1, name: host } })
  expect([named('a', 'web-10'), named('b', 'web-2'), named('app-01', null)].sort(byName).map((a) => a.hostname)).toEqual(['app-01', 'b', 'a'])
})

test('an agent is taken off with what put it there', () => {
  expect(uninstallCommand('Debian GNU/Linux 13 (trixie)')).toBe('sudo apt purge sentinel-agent')
  expect(uninstallCommand('openSUSE Leap 15.6')).toContain('zypper')
  expect(uninstallCommand('AlmaLinux 9.6')).toContain('dnf')
  expect(uninstallCommand('Arch Linux')).toContain('systemctl disable --now sentinel-agent')
})

test('an agent that looks like a host is a question', () => {
  const host = { id: 8, name: 'Files 01' }
  const asks = (reason: string, state: Agent['state'] = 'waiting') => looksLike({ state, reason, may_be: { host, by: 'name' } })
  expect(['same_name', 'same_address', 'host_has_agent'].map((r) => asks(r))).toEqual([host, host, host])
  // Something else is wrong with these.
  expect([asks('used_token'), asks('clone'), asks('copy'), asks('same_name', 'revoked')]).toEqual([undefined, undefined, undefined, undefined])
})
