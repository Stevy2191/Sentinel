import { seed, sql } from './seed'

export default async function setup() {
  await seed()
  // Sensitive changes want a second step from the last 5 minutes, also when
  // the demo server is still running from an earlier round.
  sql('UPDATE sessions SET mfa_at = now() WHERE NOT mfa_pending')
}
