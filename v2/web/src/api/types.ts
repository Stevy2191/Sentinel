// Shapes of /api/v2 answers used by the shell. The full description is at
// /api/v2/openapi.json.

export interface User {
  id: number
  username: string
  display_name: string
  email: string | null
  source: 'local' | 'ad' | 'entra'
  must_change_password: boolean
}

export type Permission =
  | 'inventory.edit'
  | 'configs.view'
  | 'media.view'
  | 'problems.act'
  | 'tools.use'
  | 'api.use'
  | 'users.manage'
  | 'settings.manage'
  | 'credentials.manage'
  | 'audit.view'
  | 'devices.configure'
  | 'servers.act'

export interface Access {
  roles: Array<{ id: number; name: string }>
  admin: boolean
  permissions: Permission[]
  /** Where they hold them: everywhere, or on the hosts of some groups. */
  grants: Array<{ permissions: Permission[]; everywhere: boolean; host_groups: number[] }>
  /** Folders and sites they are limited to; empty means everywhere. */
  scope: number[]
  /** Whether they may have API tokens: `api.use`. */
  tokens: boolean
  /** The page their roles open after signing in. */
  start_page: string | null
}

export interface Me {
  user: User
  access: Access
  preferences: StoredPrefs
  server: ServerLook
}

/** The server's name, and the look for who picked nothing. */
export interface ServerLook {
  name: string
  theme: 'dark' | 'light' | 'system'
  fun: boolean
  /** The eye in the logo moves. */
  eye: boolean
}

/** What the user picked for themselves; null is the default. */
export interface StoredPrefs {
  theme: 'dark' | 'light' | 'system' | null
  time_zone: string | null
  start_page: string | null
  fun: boolean | null
  closed_groups: string[] | null
  getting_started: boolean | null
}

export interface SetupStatus {
  step: 'account' | 'continue' | 'done'
}

export interface EffectiveSetting {
  key: string
  value: unknown
}

/** What an account can use as its second step, besides recovery codes. */
export interface SecondSteps {
  authenticator: boolean
  passkey: boolean
}

export interface MfaStatus {
  authenticator: boolean
  passkeys: number
  recovery_codes_left: number
  /** Confirmed in the last few minutes. */
  recent: boolean
  /** Can confirm at Microsoft. */
  microsoft: boolean
  /** Signing in asks for a second step. */
  required: boolean
  /** Confirms with the password, as no second step is asked for. */
  password: boolean
}

export interface Passkey {
  id: number
  name: string
  created_at: string
  last_used_at: string | null
}

/** A browser the user is signed in on. */
export interface Session {
  id: number
  current: boolean
  created_at: string
  last_seen_at: string
  source_ip: string | null
  user_agent: string | null
}
