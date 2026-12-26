import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Choose } from '../alerts/Choose'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { Button, Checkbox, Field, Modal, Select, TextInput } from '../ui'
import { useHostGroups } from '../users/access'
import type { Rule, RuleState } from './configs'
import { SYSTEMS } from './systems'

const EMPTY = { name: '', must: true, lines: [] as string[], regex: false, systems: [] as string[], host_groups: [] as Rule['host_groups'], state: 'warning' as RuleState, enabled: true }

/** What a configuration must have, or must not. */
export function RuleDialog({ rule, onClose }: { rule?: Rule; onClose: () => void }) {
  const client = useQueryClient()
  const groups = useHostGroups()
  const [draft, setDraft] = useState(() => (rule ? { ...rule } : EMPTY))
  const [text, setText] = useState(draft.lines.join('\n'))
  const set = (part: Partial<typeof draft>) => setDraft((d) => ({ ...d, ...part }))
  const done = async () => {
    await client.invalidateQueries({ queryKey: ['configs'] })
    onClose()
  }
  const save = useMutation({
    mutationFn: () => {
      const { name, must, regex, systems, state, enabled } = draft
      const body = { name, must, regex, systems, state, enabled, lines: text.split('\n').filter((l) => l.trim() !== ''), host_groups: draft.host_groups.map((g) => g.id) }
      return rule ? api('PUT', `/configs/rules/${rule.id}`, body) : api('POST', '/configs/rules', body)
    },
    onSuccess: done,
  })
  const remove = useMutation({ mutationFn: () => api('DELETE', `/configs/rules/${rule?.id}`), onSuccess: done })
  const row = (g: { id: number; name: string }) => ({ key: String(g.id), id: g.id, name: g.name })
  const error = (f: string) => fieldError(save.error, f)
  return (
    <Modal
      open
      onClose={onClose}
      title={rule ? 'Change rule' : 'New rule'}
      size="lg"
      footer={
        <>
          {rule && (
            <Button className="mr-auto" busy={remove.isPending} onClick={() => remove.mutate()}>
              Delete
            </Button>
          )}
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="config-rule" busy={save.isPending}>
            Save
          </Button>
        </>
      }
    >
      <form
        id="config-rule"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <TextInput label="Name" required maxLength={100} value={draft.name} onChange={(e) => set({ name: e.target.value })} error={error('name')} />
        <div className="grid gap-4 sm:grid-cols-2">
          <Select label="The configuration" value={draft.must ? 'must' : 'not'} onChange={(e) => set({ must: e.target.value === 'must' })} options={[{ value: 'must', label: 'must have all of these lines' }, { value: 'not', label: 'must not have any of these lines' }]} />
          <Select label="When it does not" value={draft.state} onChange={(e) => set({ state: e.target.value as RuleState })} options={[{ value: 'none', label: 'Only show it here' }, { value: 'warning', label: 'Problem: warning' }, { value: 'critical', label: 'Problem: critical' }]} />
        </div>
        <Field label="Lines" required error={error('lines')} help={draft.regex ? undefined : 'A * stands for anything. Spaces at the start do not matter.'}>
          {({ id, describedBy, invalid }) => (
            <textarea id={id} aria-describedby={describedBy} aria-invalid={invalid || undefined} rows={4} spellCheck={false} value={text} onChange={(e) => setText(e.target.value)} placeholder={draft.must ? 'ntp server *' : 'transport input *telnet*'} className="w-full resize-y rounded-md border border-line bg-bg px-3 py-2 font-mono text-sm placeholder:text-muted/70" />
          )}
        </Field>
        <Checkbox label="The lines are regular expressions" checked={draft.regex} onChange={(e) => set({ regex: e.target.checked })} />
        <fieldset>
          <legend className="mb-2 text-sm font-medium">For</legend>
          <div className="grid gap-2 sm:grid-cols-2">
            {Object.entries(SYSTEMS).map(([key, name]) => (
              <Checkbox key={key} label={name} checked={draft.systems.includes(key)} onChange={(e) => set({ systems: Object.keys(SYSTEMS).filter((s) => (s === key ? e.target.checked : draft.systems.includes(s))) })} />
            ))}
          </div>
          {error('systems') && <p className="mt-1.5 text-sm text-crit">{error('systems')}</p>}
          <div className="mt-3 flex flex-wrap items-center gap-2 text-sm">
            <span className="text-muted">Only in</span>
            <Choose title="Host groups" none="All devices" picked={draft.host_groups.map(row)} rows={groups.data?.map(row)} error={groups.error} onChange={(p) => set({ host_groups: p.map(({ id, name }) => ({ id, name })) })} />
          </div>
        </fieldset>
        <FormError error={save.error ?? remove.error} shown={['name', 'lines', 'systems']} />
      </form>
    </Modal>
  )
}
