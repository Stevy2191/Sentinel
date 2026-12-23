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
  | 'problems.act'
  | 'tools.use'
  | 'users.manage'
  | 'settings.manage'
  | 'audit.view'
  | 'devices.configure'
  | 'servers.act'

export interface Access {
  roles: Array<{ id: number; name: string }>
  admin: boolean
  permissions: Permission[]
  /** Folders and sites they are limited to; empty means everywhere. */
  scope: number[]
}

export interface Me {
  user: User
  access: Access
}

export interface SetupStatus {
  step: 'account' | 'continue' | 'done'
}

export interface EffectiveSetting {
  key: string
  value: unknown
}
