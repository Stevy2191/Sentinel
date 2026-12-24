import { useRef, useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { SettingField } from '../inventory/SettingDialog'
import { SETTINGS } from '../inventory/settings'
import { useTimeZone } from '../time/useTimeZone'
import { fromZoned, toZoned } from '../time/zoned'
import { Button, Checkbox, Modal, TextInput } from '../ui'
import { ConditionRow } from './ConditionRow'
import { fromDraft, settingsFrom, toDraft, type ConditionDraft, type Rule, type RuleSet } from './rules'

/** A new rule at the end of a set, or changes to one. */
export function RuleDialog({ set, rule, onClose }: { set: RuleSet; rule?: Rule; onClose: () => void }) {
  const client = useQueryClient()
  const zone = useTimeZone()
  const rows = useRef(rule?.conditions.length ?? 0)
  const [conditions, setConditions] = useState<ConditionDraft[]>(() => rule?.conditions.map(toDraft) ?? [])
  const [name, setName] = useState(rule?.host_name ?? '')
  const single = set.settings.length === 1
  const [typed, setTyped] = useState<Record<string, string>>(() =>
    Object.fromEntries(set.settings.map((s) => [s.key, rule ? String(rule.settings[s.key] ?? '') : single ? String(s.default) : ''])),
  )
  const [enabled, setEnabled] = useState(rule?.enabled ?? true)
  const [expires, setExpires] = useState(rule?.expires_at ? toZoned(rule.expires_at, zone) : '')
  const [note, setNote] = useState(rule?.note ?? '')
  const save = useMutation({
    mutationFn: () => {
      const body = {
        conditions: conditions.map(fromDraft),
        host_name: name.trim() || null,
        settings: settingsFrom(set, typed, rule?.settings ?? {}),
        enabled,
        expires_at: expires ? fromZoned(expires, zone) : null,
        note,
      }
      return rule ? api('PUT', `/rules/${rule.id}`, body, undefined, 'now') : api('POST', `/rule-sets/${set.key}/rules`, body, undefined, 'now')
    },
    onSuccess: async () => {
      await client.invalidateQueries()
      onClose()
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      size="lg"
      title={rule ? `Rule ${rule.position + 1} of ${set.title}` : `New rule for ${set.title}`}
      description={rule ? undefined : 'It goes at the end of the list. Rules above it win; move it up if it should.'}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="rule" busy={save.isPending}>
            Review
          </Button>
        </>
      }
    >
      <form
        id="rule"
        className="space-y-6"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <fieldset className="space-y-3">
          <legend className="font-medium">Applies to</legend>
          <p className="text-sm text-muted">
            {conditions.length === 0 && !name.trim()
              ? 'Every host, until you add a condition.'
              : 'Two of the same kind mean either one (folder HQ or Annex). Different kinds must all match.'}
          </p>
          {conditions.map((c, i) => (
            <ConditionRow
              key={c.row}
              number={i + 1}
              value={c}
              onChange={(next) => setConditions(conditions.map((x) => (x.row === c.row ? next : x)))}
              onRemove={() => setConditions(conditions.filter((x) => x.row !== c.row))}
            />
          ))}
          <Button
            size="sm"
            onClick={() => {
              rows.current += 1
              setConditions([...conditions, { row: rows.current, kind: 'folder', value: '', subfolders: true }])
            }}
          >
            + Condition
          </Button>
        </fieldset>

        <fieldset className="space-y-3">
          <legend className="font-medium">Gives them</legend>
          {!single && <p className="text-sm text-muted">Leave a setting empty and the rule says nothing about it.</p>}
          <div className={single ? '' : 'grid gap-4 sm:grid-cols-2'}>
            {set.settings.map(({ key }) => {
              const def = SETTINGS.find((s) => s.key === key)
              return def && <SettingField key={key} def={def} value={typed[key] ?? ''} onChange={(v) => setTyped({ ...typed, [key]: v })} />
            })}
          </div>
        </fieldset>

        <TextInput label="Note" value={note} maxLength={500} onChange={(e) => setNote(e.target.value)} help="Why this rule exists, for whoever finds it later." error={fieldError(save.error, 'note')} />

        <details open={!!rule && (name !== '' || expires !== '' || !enabled)}>
          <summary className="cursor-pointer text-sm text-brand">Advanced</summary>
          <div className="mt-3 space-y-4">
            <TextInput
              label="Host name matches"
              value={name}
              maxLength={200}
              onChange={(e) => setName(e.target.value)}
              className="font-mono"
              help="A regular expression, any case, such as ^core-sw- for names that start with it."
              error={fieldError(save.error, 'host_name')}
            />
            <TextInput label="Stops applying" type="datetime-local" value={expires} onChange={(e) => setExpires(e.target.value)} help={`For a temporary change. Time zone: ${zone}.`} error={fieldError(save.error, 'expires_at')} />
            <Checkbox label="Turned on" help="Turn a rule off to keep it without using it." checked={enabled} onChange={(e) => setEnabled(e.target.checked)} />
          </div>
        </details>
        <FormError error={save.error} shown={['note', 'host_name', 'expires_at']} />
      </form>
    </Modal>
  )
}
