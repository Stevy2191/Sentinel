import { describe, expect, it } from 'vitest'
import { narrowRows, slimLog, type CompareRow } from './log'

describe('nagios.log', () => {
  it('keeps what matters, a line now and then, and the last one', () => {
    const lines = [
      '[1000] Auto-save of retention data completed successfully.',
      '[1010] EXTERNAL COMMAND: PROCESS_SERVICE_CHECK_RESULT;x',
      '[1020] HOST ALERT: web-01;DOWN;HARD;1;lost',
      '[1030] SERVICE NOTIFICATION: sam;web-01;SSH;CRITICAL;mail;x',
      '[1040] wproc: noise',
      '[5000] wproc: later noise',
      '[5010] Caught SIGTERM, shutting down...',
      '[5020] the end',
    ]
    expect(slimLog(lines.join('\r\n')).split('\n')).toEqual([lines[0], lines[2], lines[3], lines[5], lines[6], lines[7]])
    expect(slimLog('not a log')).toBe('not a log')
  })
  it('narrows by who found it and how long it lasted', () => {
    const row = (found_by: CompareRow['found_by'], to: number | null): CompareRow => {
      const side = { from: 0, to, state: 'DOWN', output: '', told: true, downtime: false }
      return { found_by, host_id: 1, host: 'a', service_id: null, service: null, nagios: found_by === 'sentinel' ? null : side, sentinel: found_by === 'nagios' ? null : side, problem_id: null }
    }
    const rows = [row('both', 900), row('nagios', 60), row('sentinel', null)]
    expect(narrowRows(rows, { found: 'one', least: 0 }, 1000)).toHaveLength(2)
    expect(narrowRows(rows, { found: 'one', least: 300 }, 1000)).toEqual([rows[2]])
    expect(narrowRows(rows, { found: 'all', least: 0 }, 1000)).toHaveLength(3)
    expect(narrowRows(rows, { found: 'nagios', least: 0 }, 1000)).toEqual([rows[1]])
  })
})
