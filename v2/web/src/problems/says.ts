// What is wrong, in plain words, from the name of a check and what it said.
// The server has the same in `alerts/says.rs`; `says.json` tests both.

/** Of a host; the other titles have its name in front. */
export const NO_ANSWER = "Doesn't answer ping"

/** Names that say how it should be, and what it is when it is not. */
const GOOD = [
  [' works', ' does not work'],
  [' is up', ' is down'],
  [' is online', ' is offline'],
  [' is running', ' is not running'],
  [' is reachable', ' is not reachable'],
  [' is OK', ' is not OK'],
] as const

/** What is wrong with a service; null when its name is all there is to say. */
export function wrong(service: string, output: string): string | null {
  // The words of the person who added it.
  const gives = output.indexOf('. The device gives "')
  const means = gives < 0 ? '' : (output.slice(0, gives).split('. ')[0] ?? '').trim()
  if (means) return means
  if (output.startsWith('The port is down')) return `${service} is down`
  if (service === 'Ping') {
    if (output.startsWith('CRITICAL: No replies from ')) return NO_ANSWER
    if (output.includes('% loss (limit ')) return 'Ping loses packets'
    if (output.includes(': Round trip ') && output.includes(' (limit ')) return 'Ping is slow'
  }
  if (output.startsWith('CRITICAL') || (output.startsWith('The device gives "') && output.includes('", but it should '))) {
    const good = GOOD.find(([end]) => service.endsWith(end))
    if (good) return service.slice(0, -good[0].length) + good[1]
  }
  if (/^(Certificate|Domain)/.test(service)) {
    if (output.includes(' expired on ')) return `${service} has expired`
    if (output.includes(' expires ') && !output.startsWith('OK')) return `${service} expires soon`
  }
  // "Network errors eth0 is high" is no English: those keep their name.
  if (service.split(' ').slice(0, 2).some((w) => w.endsWith('s') && !w.endsWith('ss'))) return null
  const level = /, CRIT at (.*?)(?:, |$)/s.exec(output) ?? /, WARN at (.*?)(?:, |$)/s.exec(output)
  const low = level ? level[1]?.includes(' or less') : output.includes(' until above ')
  const high = level ? !low : output.includes(' until below ')
  if (high && /^(Disk|Storage)/.test(service) && !service.endsWith(' busy')) return `${service} is almost full`
  return low ? `${service} is low` : high ? `${service} is high` : null
}
