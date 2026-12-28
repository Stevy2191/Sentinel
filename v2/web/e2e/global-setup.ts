import { seed, sql } from './seed'

export default async function setup() {
  await seed()
  // Sensitive changes want a second step from the last 5 minutes, also when
  // the demo server is still running from an earlier round. The whole round
  // can take longer than that, so theirs lasts an hour more.
  sql("UPDATE sessions SET mfa_at = now() + interval '1 hour' WHERE NOT mfa_pending")
}
