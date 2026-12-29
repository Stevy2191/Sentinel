// Checks from scripts on a server. The agent's part:
// crates/sentinel-agent/src/scripts.rs.
import type { DeviceValue } from '../devices/ports'

const HOW: Record<string, string> = { ok: 'OK', warning: 'Warning', critical: 'Critical', unknown: 'Unknown' }

export const scriptFolder = (windows: boolean) => (windows ? 'C:\\ProgramData\\Sentinel Agent\\checks' : '/etc/sentinel-agent/checks')

/** `Warning: 27 hours old`, from `warning, 27 hours old`. */
export function sayCheck(v: DeviceValue | undefined): string {
  if (!v?.text) return 'Not known now'
  const [how = '', ...rest] = v.text.split(',')
  const text = rest.join(',').trim()
  const state = HOW[how] ?? how
  return text ? `${state}: ${text}` : state
}

/** Those that could not be run or read, and why. */
export const failedScripts = (values: DeviceValue[]) =>
  values.filter((v) => v.metric === 'script_state' && v.text?.startsWith('failed')).map((v) => ({ name: v.instance, why: (v.text ?? '').replace(/^failed,?\s*/, '') }))
