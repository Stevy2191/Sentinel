import type { Me } from '../api/types'
import { mayOpen } from '../auth/session'
import { groupOf, PAGES } from '../app/pages'
import { folderPath, type Folder } from '../inventory/queries'

export type HitGroup = 'Hosts' | 'Services' | 'Outside services' | 'Folders' | 'On the network' | 'Pages' | 'Help'

export interface Hit {
  group: HitGroup
  key: string
  to: string
  title: string
  /** An address, a host, a part of an article. */
  detail?: string
}

// Words people type for a page that is called something else.
const ALSO: Record<string, string> = {
  '/': 'home dashboard start',
  '/hosts': 'devices servers switches',
  '/services': 'checks monitors',
  '/tools/find': 'where is mac address port plugged serial number maker',
  '/outside': 'cloud vendor status page down them or us down detector microsoft teams zoom webex google',
  '/latency': 'ping packet loss jitter round trip smokeping',
  '/tools/network': 'ping mtr traceroute dns lookup port scan tls ssl certificate subnet calculator mac vendor oui',
  '/config/hosts/new': 'new device create server switch website domain certificate port dns backup job monitor',
  '/config/folders': 'locations',
  '/config/rules': 'limits intervals',
  '/admin/users': 'people accounts permissions',
  '/admin/auth': 'mfa passwords passkeys sign in',
  '/admin/audit': 'who changed history',
  '/profile': 'theme password time zone passkeys my account',
}

/** All words start some word of the text. */
function matches(query: string, text: string): boolean {
  const words = text.toLowerCase().split(/[^\p{L}\p{N}]+/u)
  return query
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
    .every((q) => words.some((w) => w.startsWith(q)) || (q.length > 2 && text.toLowerCase().includes(q)))
}

export function findPages(query: string, me: Me): Hit[] {
  return PAGES.filter((p) => !p.path.includes(':') && mayOpen(me, p) && matches(query, `${p.title} ${ALSO[p.path] ?? ''}`)).map((p) => ({
    group: 'Pages',
    key: p.path,
    to: p.path,
    title: p.title,
    detail: groupOf(p),
  }))
}

export function findFolders(query: string, folders: Folder[]): Hit[] {
  return folders
    .filter((f) => matches(query, f.name))
    .slice(0, 4)
    .map((f) => ({ group: 'Folders', key: `f${f.id}`, to: `/hosts?folder_id=${f.id}`, title: f.name, detail: f.path.length > 1 ? folderPath(f) : f.site ? 'Site' : undefined }))
}

/** The arrow keys go around. */
export const step = (at: number, by: number, count: number) => (count === 0 ? 0 : (at + by + count) % count)
