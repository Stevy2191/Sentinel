import { useState } from 'react'
import { PickList, Picker } from '../list/Picker'
import type { Picked } from '../list/picking'
import { Popover } from '../ui'

const MOST = 500

const Names = ({ picked, none }: { picked: Array<{ name: string }>; none: string }) => (
  <span className="max-w-60 truncate">{picked.length === 0 ? none : picked.length > 2 ? `${picked.slice(0, 2).map((p) => p.name).join(', ')} +${picked.length - 2}` : picked.map((p) => p.name).join(', ')}</span>
)

interface ChooseProps<T> {
  /** Names the panel and its search box, such as "Host groups". */
  title: string
  /** On the button while nothing is chosen. */
  none: string
  picked: T[]
  onChange: (picked: T[]) => void
  rows: T[] | undefined
  error?: Error | null
}

/** A button that names what is chosen, and opens a list to choose from. */
export function Choose<T extends { key: string; name: string }>({ title, none, picked, onChange, rows, error = null }: ChooseProps<T>) {
  const [text, setText] = useState('')
  const taken = new Set(picked.map((p) => p.key))
  const wanted = text.trim().toLowerCase()
  return (
    <Popover label={<Names picked={picked} none={none} />} title={title} align="left">
      {() => <PickList label={`Search ${title.toLowerCase()}`} text={text} onText={setText} picked={picked} onChange={onChange} keyOf={(p) => p.key} rows={rows?.filter((r) => !taken.has(r.key) && r.name.toLowerCase().includes(wanted))} error={error} most={MOST} />}
    </Popover>
  )
}

/** The same for hosts, which the server searches. */
export function ChooseHosts({ picked, onChange }: { picked: Picked[]; onChange: (picked: Picked[]) => void }) {
  return (
    <Popover label={<Names picked={picked} none="Choose hosts" />} title="Hosts" align="left">
      {() => <Picker of="hosts" label="Search hosts" picked={picked} onChange={onChange} most={MOST} />}
    </Popover>
  )
}
