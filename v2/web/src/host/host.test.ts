import { describe, expect, it } from 'vitest'
import { changeLines, hostCheckText, openProblems, rdpFile, sshLink, type ConfigChange, type Host, latestEvents } from './host'
import { EMPTY_HOST, fromDraft, toDraft } from './host-draft'
import { sourceText, type RuleSetExplain } from './settings-source'

const HOST = {
  id: 7,
  name: 'core-sw-01',
  kind: 'port',
  address: '10.20.0.2',
  dns_name: 'core-sw-01.example.org',
  addresses: ['10.20.1.2', '2001:db8::2'],
  check_mode: 'tcp',
  check_port: 22,
  check_target: 'dns_name',
  notes: 'In rack A1',
  links: [{ title: 'Vendor case', url: 'https://support.example.org/case/12' }],
} as Host

describe('host form', () => {
  it('sends back what it was given', () => {
    const { name, kind, address, dns_name, addresses, check_mode, check_port, check_target, notes, links } = HOST
    expect(fromDraft(toDraft(HOST))).toEqual({ name, kind, address, dns_name, addresses, check_mode, check_port, check_target, notes, links })
  })

  it('leaves out what does not apply', () => {
    const sent = fromDraft({ ...EMPTY_HOST, name: ' www ', dns_name: 'www.example.org', check_port: '99999', check_target: 'dns_name', links: '\nhttps://example.org\n' })
    expect(sent).toMatchObject({ name: 'www', address: null, check_port: null, check_target: null, links: [{ url: 'https://example.org', title: '' }] })
    expect(fromDraft({ ...EMPTY_HOST, check_mode: 'tcp', check_port: '99999' }).check_port).toBeNull()
  })
})

describe('open problems', () => {
  it('sets those apart that another one of the host causes', () => {
    const p = (id: number, root_id: number | null, closed_at: string | null = null) => ({ id, root_id, closed_at })
    const ids = (all: Array<ReturnType<typeof p>>) => Object.values(openProblems(all)).map((x) => x.map((y) => y.id))
    // 5: its cause is of another host. 6: its cause is over.
    expect(ids([p(1, null), p(2, 1), p(3, 1), p(4, null), p(5, 99), p(6, 7), p(7, null, '2026-12-27T00:00:00Z')])).toEqual([[1, 4, 5, 6], [2, 3]])
  })
})

describe('host texts', () => {
  it('says what the host check does', () => {
    expect(hostCheckText(HOST)).toBe('Port 22 on core-sw-01.example.org')
    expect(hostCheckText({ ...HOST, check_mode: 'icmp', check_target: 'address' })).toBe('Ping 10.20.0.2')
  })

  it('makes links other programs open', () => {
    expect(sshLink('10.20.0.2')).toBe('ssh://10.20.0.2')
    expect(sshLink('2001:db8::2')).toBe('ssh://[2001:db8::2]')
    expect(rdpFile('10.20.0.2')).toContain('full address:s:10.20.0.2\r\n')
  })

  it('lists changes a person made', () => {
    const change = {
      action: 'update',
      diff: [
        { path: 'address', before: '10.20.0.2', after: null },
        { path: 'notes_html', before: '<p>a</p>', after: '<p>b</p>' },
        { path: 'params.port', before: 22, after: 2222 },
        { path: 'folder_id', before: 1, after: 6 },
        { path: 'folder_path', before: [], after: ['HQ', 'Services'] },
      ],
    } as ConfigChange
    expect(changeLines(change)).toEqual(['address: 10.20.0.2 → nothing', 'check settings port: 22 → 2222', 'folder: All hosts → HQ / Services'])
    expect(changeLines({ ...change, action: 'create' })).toEqual([])
  })

  it('names where a setting comes from', () => {
    const sets = [{ rule_set: 'x', title: 'Check timing', rules: [{ rule_id: 9, position: 1, matched: true, reason: null, gives: [] }], settings: [] }] as RuleSetExplain[]
    expect(sourceText({ kind: 'rule', rule_id: 9 }, sets)).toBe('Rule 2 of Check timing')
    expect(sourceText({ kind: 'folder', folder_id: 1, folder_name: 'HQ' })).toBe('Folder HQ')
  })
})

it('the latest events, without what another problem caused', () => {
  const p = (id: number, opened_at: string, closed_at: string | null, root_id: number | null = null) => ({ id, opened_at: `2027-01-01T${opened_at}:00Z`, closed_at: closed_at && `2027-01-01T${closed_at}:00Z`, root_id })
  const events = latestEvents([p(1, '10:00', null), p(2, '10:01', null, 1), p(3, '08:00', '11:00'), p(4, '07:00', '07:30', 99)], 4)
  expect(events.map((e) => [e.problem.id, e.ended])).toEqual([
    [3, true],
    [1, false],
    [3, false],
    [4, true],
  ])
})
