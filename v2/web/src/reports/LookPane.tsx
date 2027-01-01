import { useRef } from 'react'
import { Button, Checkbox, Select, TextInput } from '../ui'
import type { Setup } from './types'

interface LookPaneProps {
  setup: Setup
  onChange: (to: Partial<Setup>) => void
  /** The organization's logo, one for all reports. */
  logo: string | null
  /** For people who may change it. */
  onLogo?: (file: File | null) => void
}

const COLORS = [
  ['#1f5a73', 'Blue-green'],
  ['#1d4e89', 'Blue'],
  ['#2f6b3a', 'Green'],
  ['#7a2e2e', 'Red'],
  ['#5b4a8a', 'Purple'],
  ['#333a41', 'Gray'],
] as const

/** Name, logo, color and paper. */
export function LookPane({ setup: s, onChange, logo, onLogo }: LookPaneProps) {
  const file = useRef<HTMLInputElement>(null)
  const set = (to: Partial<Setup['look']>) => onChange({ look: { ...s.look, ...to } })
  return (
    <div className="space-y-4">
      <TextInput label="Title on the report" maxLength={150} value={s.title} placeholder={s.name} onChange={(e) => onChange({ title: e.target.value })} />
      <TextInput label="Organization" maxLength={150} value={s.look.organization} onChange={(e) => set({ organization: e.target.value })} />
      <div className="space-y-2">
        <Checkbox label="Logo" checked={s.look.logo} onChange={(e) => set({ logo: e.target.checked })} />
        <div className="flex flex-wrap items-center gap-3">
          {logo && <img src={logo} alt="Your logo" className="h-10 max-w-40 rounded bg-paper object-contain p-1" />}
          {onLogo && (
            <>
              <input ref={file} type="file" accept="image/png,image/jpeg" className="hidden" aria-label="Logo file" onChange={(e) => e.target.files?.[0] && onLogo(e.target.files[0])} />
              <Button size="sm" onClick={() => file.current?.click()}>
                {logo ? 'Change' : 'Upload a logo'}
              </Button>
              {logo && (
                <Button size="sm" variant="ghost" onClick={() => onLogo(null)}>
                  Remove
                </Button>
              )}
            </>
          )}
        </div>
      </div>
      <fieldset>
        <legend className="mb-1.5 text-sm font-medium">Color</legend>
        <div className="flex flex-wrap items-center gap-2">
          {COLORS.map(([value, name]) => (
            <button key={value} type="button" aria-label={name} title={name} aria-pressed={s.look.color === value} onClick={() => set({ color: value })} style={{ backgroundColor: value }} className="h-8 w-8 rounded-full ring-offset-2 ring-offset-surface aria-pressed:ring-2 aria-pressed:ring-brand" />
          ))}
          <input type="color" aria-label="Another color" title="Another color" value={s.look.color} onChange={(e) => set({ color: e.target.value })} className="h-8 w-10 cursor-pointer rounded border border-line bg-bg p-0.5" />
        </div>
      </fieldset>
      <Select
        label="Paper"
        value={s.look.paper}
        onChange={(e) => set({ paper: e.target.value as 'letter' | 'a4' })}
        options={[
          { value: 'letter', label: 'US Letter' },
          { value: 'a4', label: 'A4' },
        ]}
      />
      <TextInput label="Foot of every page" maxLength={200} value={s.look.footer} placeholder="Internal use only" onChange={(e) => set({ footer: e.target.value })} />
    </div>
  )
}
