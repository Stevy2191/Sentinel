import type { ReactNode } from 'react'
import { PageHeader } from '../app/PageHeader'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { UnsavedGuard } from '../feedback/UnsavedGuard'
import { Button, useToast } from '../ui'
import { shortened, useServerSettings, useSettingsForm, type ServerSetting, type SettingsForm } from './form'

interface SettingsPageProps {
  title: string
  detail: string
  /** The settings this page shows, for the errors that show at a field. */
  keys: string[]
  children: (form: SettingsForm) => ReactNode
}

/** A page of server settings with one Save at the top. */
export function SettingsPage({ title, detail, keys, children }: SettingsPageProps) {
  const settings = useServerSettings()
  if (settings.data) {
    return (
      <Form title={title} detail={detail} keys={keys} settings={settings.data}>
        {children}
      </Form>
    )
  }
  return (
    <div className="space-y-4">
      <PageHeader title={title} detail={detail} />
      {settings.isError ? <ErrorState error={settings.error} what="the settings" onRetry={() => void settings.refetch()} /> : <div className="h-96 animate-pulse rounded-xl bg-surface" />}
    </div>
  )
}

function Form({ title, detail, keys, settings, children }: SettingsPageProps & { settings: ServerSetting[] }) {
  const toast = useToast()
  const { form, edits, dirty, save } = useSettingsForm(settings)
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        save.mutate(undefined, { onSuccess: () => toast.push({ kind: 'success', title: 'Settings saved' }) })
      }}
      className="space-y-4"
    >
      <PageHeader
        title={title}
        detail={detail}
        actions={
          <Button type="submit" variant="primary" disabled={!dirty} busy={save.isPending}>
            Save
          </Button>
        }
      />
      <FormError error={save.error} shown={keys} />
      {shortened(settings, edits).length > 0 && (
        <p role="status" className="rounded-md border border-warn/40 bg-warn/10 px-3 py-2 text-sm">
          ⚠ A shorter time deletes the older data for good, within an hour of saving.
        </p>
      )}
      {children(form)}
      <UnsavedGuard dirty={dirty} />
    </form>
  )
}
