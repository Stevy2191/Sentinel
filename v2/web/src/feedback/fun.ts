// Loading messages and other small jokes. Never in reports, TV mode,
// status pages or the audit log; off per person in their preferences.
// Those in alerts are the server's (alerts/jokes.rs), with a switch of their own.

export const LOADING_LINES = [
  'Asking the switches nicely…',
  'Counting packets…',
  'Untangling cables…',
  'Checking whether it is DNS…',
  'Waiting for spanning tree to converge…',
  'Turning it off and on again…',
  'Looking for the any key…',
  'Following the blinking lights…',
  'Negotiating full duplex…',
  'Blaming the firewall…',
  'Pinging the pinger…',
  'Finding who unplugged it…',
] as const

export function loadingLine(random = Math.random()): string {
  return LOADING_LINES[Math.floor(random * LOADING_LINES.length)] ?? LOADING_LINES[0]
}
