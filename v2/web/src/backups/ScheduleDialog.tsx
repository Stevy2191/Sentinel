import { useState, type FormEvent } from 'react'
import { FormError } from '../feedback/FormError'
import { SettingCheck, SettingNumber } from '../settings/fields'
import { useSettingsForm, type ServerSetting } from '../settings/form'
import { Button, Modal, TextInput } from '../ui'

const FIELDS = ['backup.nightly', 'backup.time', 'backup.keep_daily', 'backup.keep_weekly', 'backup.keep_monthly', 'backup.trial']

/** When Sentinel backs itself up, and how many it keeps. */
export function ScheduleDialog({ settings, onClose }: { settings: ServerSetting[]; onClose: () => void }) {
  const { form, dirty, save } = useSettingsForm(settings)
  const [id] = useState('backup-schedule')
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (dirty) save.mutate(undefined, { onSuccess: onClose })
    else onClose()
  }
  return (
    <Modal
      open
      onClose={onClose}
      title="Schedule"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form={id} busy={save.isPending}>
            Save
          </Button>
        </>
      }
    >
      <form id={id} onSubmit={submit} className="space-y-4">
        <SettingCheck form={form} of="backup.nightly" label="Back up every night" />
        <TextInput
          label="At"
          type="time"
          required
          className="max-w-40"
          disabled={!form.setting('backup.time')?.editable || form.value('backup.nightly') !== true}
          value={String(form.value('backup.time'))}
          onChange={(e) => form.set('backup.time', e.target.value)}
          error={form.error('backup.time')}
        />
        <fieldset>
          <legend className="mb-2 text-sm font-medium">Keep the newest of each of the last</legend>
          <div className="grid gap-4 sm:grid-cols-3">
            <SettingNumber form={form} of="backup.keep_daily" label="Days" />
            <SettingNumber form={form} of="backup.keep_weekly" label="Weeks" />
            <SettingNumber form={form} of="backup.keep_monthly" label="Months" />
          </div>
        </fieldset>
        <SettingCheck form={form} of="backup.trial" label="Try one every week, and say when it does not restore" />
        <FormError error={save.error} shown={FIELDS} />
      </form>
    </Modal>
  )
}
