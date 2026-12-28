import { useMemo } from 'react'
import { folderPath, useEveryTagGroup, useFolders } from '../inventory/queries'
import { useTimePeriods } from '../settings/time-periods'
import { useHostGroups, usePeople } from '../users/access'
import { useUserGroups } from '../users/user-groups'
import { useChannels } from './media'
import type { Names } from './actions'

/** What an action can point at, by id. */
export function useNames(): Names {
  const folders = useFolders().data
  const hostGroups = useHostGroups().data
  const tags = useEveryTagGroup().data
  const periods = useTimePeriods().data
  const groups = useUserGroups().data
  const people = usePeople().data
  const channels = useChannels().data
  return useMemo(() => {
    const named = (all: Array<{ id: number; name: string }> | undefined) => {
      const by = new Map(all?.map((x) => [x.id, x.name]))
      return (id: number) => by.get(id)
    }
    const paths = new Map(folders?.map((f) => [f.id, folderPath(f)]))
    return {
      folder: (id) => paths.get(id),
      host_group: named(hostGroups),
      tag: (group, choice) => {
        const g = tags?.find((x) => x.id === group)
        const c = g?.choices.find((x) => x.id === choice)
        return g && c && `${g.name}: ${c.name}`
      },
      time_period: named(periods),
      group: named(groups),
      on_call: named(groups?.map((g) => ({ id: g.id, name: `On call: ${g.name}` }))),
      user: named(people?.map((p) => ({ id: p.id, name: p.display_name || p.username }))),
      channel: named(channels),
    }
  }, [folders, hostGroups, tags, periods, groups, people, channels])
}
