/** A host's tag in one group. */
export interface HostTag {
  group_id: number
  group: string
  choice_id: number | null
  choice: string | null
  source: { kind: 'host' | 'automatic' | 'default' | 'site' } | { kind: 'folder'; folder_name: string } | null
}

/** Where a tag comes from, in words. */
export function sourceOf(t: HostTag): string {
  switch (t.source?.kind) {
    case 'host':
      return 'set on this host'
    case 'folder':
      return `from folder ${t.source.folder_name}`
    case 'automatic':
      return 'found by Sentinel'
    case 'default':
      return 'default'
    case 'site':
      return 'from its folder'
    default:
      return ''
  }
}
