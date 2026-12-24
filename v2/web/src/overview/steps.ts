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
  /** Alerts can get out; null for someone who may not set that up. */
  alerts: boolean | null
}

/** Sentinel's own host is there from the start and does not count. */
const OWN = ['sentinel', 'sentinel-server']

export function steps(found: Found): Step[] {
  return [
    {
      title: 'Add something to monitor',
      about: 'A device, a website, a domain name: choose which, and fill in a short form.',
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
    ...(found.alerts === null
      ? []
      : [
          {
            title: 'Set up alerts',
            about: 'Choose how problems reach people.',
            to: '/config/integrations',
            about_in: 'alert-channels',
            done: found.alerts,
          },
        ]),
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
