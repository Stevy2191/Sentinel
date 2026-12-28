import { useState } from 'react'
import { folderPath, useFolders, useTagGroups } from '../inventory/queries'
import { PickList } from '../list/Picker'
import { FEW, useFound, useSettled } from '../list/picking'
import { Select } from '../ui'
import { useHostGroups } from '../users/access'
import { hostTarget, MOST, targetKey, type Target, type TargetInput } from './downtime'

const KINDS: Array<{ value: TargetInput['kind']; label: string }> = [
  { value: 'host', label: 'Hosts' },
  { value: 'service', label: 'Services' },
  { value: 'folder', label: 'Folders and sites' },
  { value: 'tag', label: 'Tags' },
  { value: 'host_group', label: 'Host groups' },
]

/** Chooses what a downtime is for. */
export function Targets({ value, onChange }: { value: Target[]; onChange: (value: Target[]) => void }) {
  const [kind, setKind] = useState<TargetInput['kind']>('host')
  const [text, setText] = useState('')
  const settled = useSettled(text)
  const asked = kind === 'host' || kind === 'service'
  const found = useFound(kind === 'service' ? 'services' : 'hosts', settled, value.length, asked)
  const folders = useFolders()
  const tags = useTagGroups()
  const groups = useHostGroups()

  const all = (): Target[] | undefined => {
    switch (kind) {
      case 'host':
        return found.data?.map(hostTarget)
      case 'service':
        return found.data?.map((s) => ({ name: s.name, input: { kind, service_id: s.id } }))
      case 'folder':
        return folders.data?.map((f) => ({ name: folderPath(f), input: { kind, folder_id: f.id } }))
      case 'tag':
        return tags.data?.flatMap((g) => g.choices.map((c) => ({ name: `${g.name}: ${c.name}`, input: { kind, group_id: g.id, choice_id: c.id } })))
      case 'host_group':
        return groups.data?.map((g) => ({ name: g.name, input: { kind, host_group_id: g.id } }))
    }
  }
  const taken = new Set(value.map(targetKey))
  const rows = all()?.filter((t) => !taken.has(targetKey(t)) && (asked || t.name.toLowerCase().includes(text.trim().toLowerCase())))
  const label = KINDS.find((k) => k.value === kind)?.label ?? ''
  return (
    <PickList
      label={`Search ${label.toLowerCase()}`}
      text={text}
      onText={setText}
      picked={value}
      onChange={onChange}
      keyOf={targetKey}
      rows={asked ? rows?.slice(0, FEW) : rows}
      error={asked ? found.error : { host: null, service: null, folder: folders.error, tag: tags.error, host_group: groups.error }[kind]}
      most={MOST}
    >
      <Select
        label="Applies to"
        value={kind}
        onChange={(e) => {
          setKind(e.target.value as TargetInput['kind'])
          setText('')
        }}
        options={KINDS}
      />
    </PickList>
  )
}
