import { describe, expect, it } from 'vitest'
import { SNMP_VALUE, applies, draftToParams, isAutomatic, isMeasured, kindDef, limitsOf, paramText, paramsToDraft, type KindDef } from './kinds'

const def = (kind: string) => kindDef(kind) as KindDef

describe('service settings', () => {
  it('come back as they were stored', () => {
    const params = {
      url: 'https://www.example.org/',
      warn_ms: 500,
      tls_verify: false,
      headers: { Accept: 'application/json', 'X-Site': 'HQ: main' },
      body: 'a\nb\n',
    }
    expect(draftToParams(def('http'), paramsToDraft(def('http'), params))).toEqual(params)
    const dns = { name: 'www.example.org', type: 'MX', expect: ['10 mail.example.org', '20 mail2.example.org'] }
    expect(draftToParams(def('dns'), paramsToDraft(def('dns'), dns))).toEqual(dns)
  })

  it('leave out what is empty or does not apply', () => {
    expect(draftToParams(def('http'), { url: ' /health ', warn_ms: '', auth: 'none', username: 'noc' })).toEqual({ url: '/health', auth: 'none' })
    expect(draftToParams(def('tcp'), { port: '22', server_name: 'x', tls: 'false' })).toEqual({ port: 22, tls: false })
  })

  it('leave wrong numbers for the server to refuse', () => {
    expect(draftToParams(def('tcp'), { port: 'ssh' })).toEqual({ port: 'ssh' })
  })

  it('know which secrets are needed', () => {
    const [password, , key] = def('http').secrets ?? []
    expect(applies(def('http'), {}, password?.when)).toBe(false)
    expect(applies(def('http'), { auth: 'basic' }, password?.when)).toBe(true)
    expect(applies(def('http'), { client_cert: '-----BEGIN' }, key?.when)).toBe(true)
  })

  it('give the limits of a measurement, defaults too', () => {
    expect(limitsOf('icmp', { crit_rtt_ms: 300 }, 'rtt_avg')).toEqual([
      { level: 'warn', value: 100, below: false },
      { level: 'crit', value: 300, below: false },
    ])
    expect(limitsOf('tcp', {}, 'connect_time')).toEqual([])
    expect(limitsOf('tls', {}, 'days_left')[0]).toEqual({ level: 'warn', value: 30, below: true })
  })

  it('tell a chosen SNMP value from what a profile reads', () => {
    const params = { part: 'value', oid: '1.3.6.1.2.1.1.3.0', warn_low: 10 }
    expect(kindDef('snmp', params)).toBe(SNMP_VALUE)
    expect(kindDef('snmp', { part: 'health' })?.fields).toEqual([])
    expect(draftToParams(SNMP_VALUE, paramsToDraft(SNMP_VALUE, params))).toEqual(params)
    expect(limitsOf('snmp', params, 'value')).toEqual([{ level: 'warn', value: 10, below: true }])
    // How a text is compared matters only with a text.
    expect(draftToParams(SNMP_VALUE, { oid: 'sysName.0', compare: 'is', expect: '' })).toEqual({ part: 'value', oid: 'sysName.0' })
  })

  it('read as words', () => {
    const [warn] = def('icmp').fields
    expect(warn && paramText(warn, {})).toEqual({ text: '100 ms', own: false })
    expect(warn && paramText(warn, { warn_rtt_ms: 40 })).toEqual({ text: '40 ms', own: true })
  })
})

it('treats what an agent reports like other checks, but whether it reports', () => {
  const reports = { kind: 'agent', params: { part: 'reports' } }
  const storage = { kind: 'agent', params: { part: 'health', metric: 'storage_pct', instance: '/' } }
  expect([isAutomatic(reports), isMeasured(reports)]).toEqual([true, false])
  expect([isAutomatic(storage), isMeasured(storage)]).toEqual([false, true])
})
