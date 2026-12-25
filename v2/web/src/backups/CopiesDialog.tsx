import { useState, type FormEvent } from 'react'
import { useMutation } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { useStepUp } from '../auth/step-up'
import { FormError } from '../feedback/FormError'
import { SettingSecret, SettingSelect, SettingText } from '../settings/fields'
import { toChanges, useSettingsForm, type ServerSetting, type SettingsForm } from '../settings/form'
import { Button, Modal } from '../ui'

const FIELDS = {
  none: [],
  share: ['backup.share_path', 'backup.share_user', 'backup.share_password'],
  s3: ['backup.s3_url', 'backup.s3_region', 'backup.s3_bucket', 'backup.s3_folder', 'backup.s3_key_id', 'backup.s3_secret'],
}
const ALL = ['backup.copies', ...FIELDS.share, ...FIELDS.s3]

/** Where Sentinel copies its backups, with a test before saving. */
export function CopiesDialog({ settings, onClose }: { settings: ServerSetting[]; onClose: () => void }) {
  const { form, edits, dirty, save } = useSettingsForm(settings)
  const guard = useStepUp()
  const changes = toChanges(settings, edits)
  const test = useMutation({ mutationFn: () => guard(() => api('POST', '/backups/copies/test', { changes })) })
  const to = form.value('backup.copies') as keyof typeof FIELDS
  // What a test said is about what was typed then.
  const shown: SettingsForm = {
    ...form,
    set: (key, value) => {
      test.reset()
      form.set(key, value)
    },
    error: (key) => form.error(key) ?? fieldError(test.error, key),
  }
  const [id] = useState('backup-copies')
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (dirty) save.mutate(undefined, { onSuccess: onClose })
    else onClose()
  }
  return (
    <Modal
      open
      onClose={onClose}
      title="Copies elsewhere"
      footer={
        <>
          {to !== 'none' && (
            <Button className="mr-auto" busy={test.isPending} disabled={save.isPending} onClick={() => test.mutate()}>
              Test
            </Button>
          )}
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form={id} busy={save.isPending}>
            Save
          </Button>
        </>
      }
    >
      <form id={id} onSubmit={submit} className="space-y-4">
        <SettingSelect
          form={shown}
          of="backup.copies"
          label="Copy each backup to"
          options={[
            { value: 'none', label: 'Nowhere' },
            { value: 'share', label: 'A Windows share or NAS' },
            { value: 's3', label: 'S3 storage' },
          ]}
        />
        {to === 'share' && (
          <>
            <SettingText form={shown} of="backup.share_path" label="Share and folder" placeholder="\\nas\backups\sentinel" />
            <div className="grid gap-4 sm:grid-cols-2">
              <SettingText form={shown} of="backup.share_user" label="User name" />
              <SettingSecret form={shown} of="backup.share_password" label="Password" />
            </div>
          </>
        )}
        {to === 's3' && (
          <>
            <SettingText form={shown} of="backup.s3_url" label="Address" type="url" placeholder="https://s3.us-east-1.amazonaws.com" />
            <div className="grid gap-4 sm:grid-cols-2">
              <SettingText form={shown} of="backup.s3_bucket" label="Bucket" />
              <SettingText form={shown} of="backup.s3_folder" label="Folder" placeholder="sentinel" />
              <SettingText form={shown} of="backup.s3_key_id" label="Key ID" />
              <SettingSecret form={shown} of="backup.s3_secret" label="Secret key" />
              <SettingText form={shown} of="backup.s3_region" label="Region" placeholder="us-east-1" />
            </div>
          </>
        )}
        {test.isSuccess && (
          <p role="status" className="text-sm">
            ✓ It works: Sentinel wrote a file there and removed it.
          </p>
        )}
        <FormError error={test.error} shown={ALL} />
        <FormError error={save.error} shown={ALL} />
      </form>
    </Modal>
  )
}
