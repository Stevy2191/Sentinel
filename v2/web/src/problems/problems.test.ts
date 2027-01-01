import { describe, expect, it } from 'vitest'
import { readList } from '../list/list-state'
import { eventTitle, fullTitle, graphHours, hoursFrom, outsideTotal, PROBLEM_FILTERS, PROBLEM_SORTS, problemQuery, problemTitle, skippedText } from './problems'
import says from './says.json'

const query = (address: string) => problemQuery(readList(new URLSearchParams(address), PROBLEM_FILTERS, PROBLEM_SORTS))

describe('problems', () => {
  it('leaves outside services out, or puts them last', () => {
    expect(query('outside=no')).toBe('limit=50&state=unfinished&suppressed=false&symptoms=false&outside=false')
    expect(query('state=closed')).not.toContain('own_first')
    const page = { items: [], total: 5, severities: { high: 3, warning: 2 }, outside: { high: 1, warning: 2 } }
    expect(outsideTotal(page, undefined)).toBe(3)
    expect(outsideTotal(page, 'disaster,high')).toBe(1)
  })
  it('asks for open ones that are not suppressed by default', () => {
    expect(query('')).toBe('limit=50&state=unfinished&suppressed=false&symptoms=false&own_first=true')
    expect(query('suppressed=yes&acked=no')).toBe('limit=50&state=unfinished&acked=false&symptoms=false&own_first=true')
  })

  it('keeps the other filters, the sorting and the page', () => {
    expect(query('q=annex&severity=high&sort=opened&dir=desc&page=2')).toBe('q=annex&severity=high&sort=opened&dir=desc&limit=50&offset=50&state=unfinished&suppressed=false&symptoms=false&own_first=true')
  })

  it('looks back', () => {
    expect(query('state=recent&suppressed=yes')).toBe('limit=50&state=all&hours=24&symptoms=false&own_first=true')
    expect(query('state=closed')).toBe('sort=opened&dir=desc&limit=50&state=closed')
    expect(query('state=closed&sort=severity')).toBe('sort=severity&limit=50&state=closed')
  })

  it('says what is wrong, as alerts do', () => {
    for (const [service = '', output = '', title = ''] of says) expect(fullTitle({ service, trigger: '', output }, 'sw-01')).toBe(title)
  })

  it('names servers that run at another site by what they do', () => {
    const p = { service: 'Running at Annex', trigger: '', output: '3 servers of HQ are running at Annex.' }
    expect(problemTitle(p)).toBe('3 servers of HQ are running at Annex')
    expect(fullTitle(p, 'app-01')).toBe('3 servers of HQ are running at Annex')
    expect(fullTitle({ ...p, output: 'app-01 is running at Annex. It belongs to HQ.' }, 'app-01')).toBe('app-01 is running at Annex')
    // A check that a person called so.
    expect(fullTitle({ ...p, output: 'HTTP 500' }, 'app-01')).toBe('app-01: Running at Annex')
    const event = { id: 1, at: '', by: null, text: '', detail: { host: 'db-01', host_id: 2 } }
    expect(eventTitle({ ...event, kind: 'moved' })).toBe('db-01 moved there too')
    expect(eventTitle({ ...event, kind: 'moved_back' })).toBe('db-01 is back')
  })

  it('names a problem', () => {
    expect(problemTitle({ service: '', trigger: '' })).toBe('Host is down')
    expect(problemTitle({ service: 'Ping', trigger: '' })).toBe('Ping')
    expect(problemTitle({ service: 'Ping', trigger: 'Slow' })).toBe('Ping: Slow')
    expect(problemTitle({ service: '', trigger: 'Disk nearly full' })).toBe('Disk nearly full')
  })

  it('says what was left alone', () => {
    expect(skippedText([{ id: 1, reason: 'It is already closed.' }, { id: 2, reason: 'It is already closed.' }, { id: 3, reason: 'It was not found.' }])).toBe(
      '2 left alone: It is already closed. 1 left alone: It was not found.',
    )
  })

  it('counts hours from now', () => {
    expect(hoursFrom(Date.parse('2026-12-23T22:00:00Z'), '4')).toBe('2026-12-24T02:00:00.000Z')
  })

  it('names a problem with its host', () => {
    expect(fullTitle({ service: '', trigger: '' }, 'core-sw-01')).toBe('core-sw-01 is down')
    expect(fullTitle({ service: 'Ping', trigger: '' }, 'core-sw-01')).toBe('core-sw-01: Ping')
    const stopped = { service: '', trigger: '', output: 'Someone stopped the agent on the host. No report for 2 min.' }
    expect(fullTitle(stopped, 'web-01')).toBe('The agent on web-01 was stopped')
    expect(problemTitle(stopped)).toBe('The agent was stopped')
    expect(fullTitle({ ...stopped, output: 'No reply.' }, 'web-01')).toBe('web-01 is down')
  })

  it('tells what happened', () => {
    const event = (kind: string, by: string | null = null, detail = {}) => eventTitle({ id: 1, at: '', kind, by, text: '', detail })
    expect(event('opened')).toBe('Problem opened')
    expect(event('severity', null, { from: 'warning', to: 'high' })).toBe('Severity from Warning to High')
    expect(event('severity', 'alex', { from: 'high', to: 'information' })).toBe('Severity from High to Information by alex')
    expect(event('unacknowledged')).toBe('Acknowledgement ended: the state changed')
    expect(event('unsuppressed', 'alex')).toBe('No longer suppressed, by alex')
    expect(event('ticket', 'alex', { ticket: null })).toBe('Ticket removed by alex')
    expect(event('ticket', null, { ticket: '101', closed: true })).toBe('Ticket 101 was closed at the service desk')
    expect(event('ticket', null, { ticket: '101', closed: true, report: true })).toBe('Ticket 101 was closed with a report')
    expect(event('ticket', null, { ticket: '101', waits: true })).toBe('Ticket 101 waits for what fixed it')
    expect(event('ticket', null, { ticket: null, failed: true })).toBe('A ticket could not be opened')
    expect(event('ticket', null, { ticket: '101', failed: true, again: true })).toBe('Ticket 101 is not up to date yet')
    expect(event('comment', 'alex', { fixed: true })).toBe('What fixed it, by alex')
    expect(event('symptom', null, { problem: 3, host: 'core-sw-01' })).toBe('Caused by a problem on core-sw-01')
    const alex = { name: 'Alex', channels: ['Email', 'Teams'] }
    expect(event('alert', null, { action: 'Tell the team', step: 1, times: 3, people: [alex] })).toBe('Tell the team told Alex (Email, Teams), 3 times')
    expect(event('alert', null, { action: 'Tell the team', recovery: true, people: [alex] })).toBe('Told that it is over: Alex (Email, Teams)')
    expect(event('alert', null, { action: 'Tell the team', people: [], reason: 'No mail server is set.' })).toBe('Nobody was told by Tell the team')
    expect(event('alert_failed', null, { person: 'Alex', channel: 'Email', error: 'x' })).toBe('Email to Alex could not be delivered')
    // A later version's.
    expect(event('escalation_step')).toBe('Escalation step')
  })

  it('goes back far enough to show how it began', () => {
    const now = Date.parse('2026-12-23T22:00:00Z')
    expect(graphHours('2026-12-23T21:00:00Z', now)).toBe(6)
    expect(graphHours('2026-12-23T16:20:00Z', now)).toBe(24)
    expect(graphHours('2026-12-01T00:00:00Z', now)).toBe(720)
    expect(graphHours('2026-10-01T00:00:00Z', now)).toBe(null)
  })
})
