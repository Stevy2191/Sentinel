/** What stands in the way of deleting a folder. */
export type Blocker = 'hosts' | 'access' | 'host_group' | 'rule' | 'action' | 'credential' | 'redundancy'

/** What deleting a folder would take along, from the server. */
export interface Deletion {
  /** The folders inside it, by path; `path` starts below it. */
  folders: Array<{ id: number; path: string[] }>
  circuits: string[]
  install_tokens: string[]
  discovery: string[]
  in_the_way: Array<{ what: Blocker; folder_id: number; text: string }>
}

/** Where each is changed. `folder` is the one to delete, `at` the one it is about. */
export const CHANGE_IT: Record<Blocker, { open: string; to: (folder: number, at: number) => string }> = {
  hosts: { open: 'See hosts', to: (folder) => `/hosts?folder_id=${folder}` },
  access: { open: 'Users and roles', to: () => '/admin/users' },
  host_group: { open: 'Tags and labels', to: () => '/config/tags' },
  rule: { open: 'Rules', to: () => '/config/rules' },
  action: { open: 'Actions', to: () => '/alerting/actions' },
  credential: { open: 'Credentials', to: () => '/config/credentials' },
  redundancy: { open: 'See site', to: (_, at) => `/sites/${at}` },
}

/** Lines about what else changes. */
export function alsoGoes(d: Deletion): string[] {
  const line = (one: string, several: string, names: string[]) => (names.length === 0 ? [] : [`${names.length === 1 ? one : several}: ${names.join(', ')}`])
  return [
    ...line('This circuit is deleted too', 'These circuits are deleted too', d.circuits),
    ...line('This agent install token stops working', 'These agent install tokens stop working', d.install_tokens),
    ...line('This in Discovery no longer puts devices here', 'These in Discovery no longer put devices here', d.discovery),
  ]
}
