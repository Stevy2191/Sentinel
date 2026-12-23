export interface Step {
  title: string
  about: string
  to: string
  /** The Help article that shows how. */
  about_in: string
  done: boolean
}

export interface Found {
  /** Names of the first few hosts. */
  hosts: string[]
  folders: number
  /** Null for someone who may not see the others. */
  users: number | null
}

/** Sentinel's own host is there from the start and does not count. */
const OWN = ['sentinel', 'sentinel-server']

export function steps(found: Found): Step[] {
  return [
    {
      title: 'Add a device',
      about: 'Type its address and check what to watch.',
      to: '/config/hosts/new',
      about_in: 'add-a-device',
      done: found.hosts.some((h) => !OWN.includes(h)),
    },
    {
      title: 'Make folders for your places',
      about: 'Hosts in a folder share its settings.',
      to: '/config/folders',
      about_in: 'folders-and-sites',
      done: found.folders > 1,
    },
    ...(found.users === null
      ? []
      : [
          {
            title: 'Invite your team',
            about: 'Everyone gets an account of their own.',
            to: '/admin/users',
            about_in: 'users-and-roles',
            done: found.users > 1,
          },
        ]),
  ]
}
