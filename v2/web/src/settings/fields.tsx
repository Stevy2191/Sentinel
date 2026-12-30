import { Checkbox, cx, Field, PasswordInput, Select, TextInput } from '../ui'
import type { SettingsForm } from './form'

interface SettingProps {
  form: SettingsForm
  /** The setting's key, such as `smtp.host`. */
  of: string
  label: string
  help?: string
}

export function SettingText({ form, of, label, help, type, placeholder }: SettingProps & { type?: 'url'; placeholder?: string }) {
  return (
    <TextInput
      label={label}
      help={help}
      type={type}
      placeholder={placeholder}
      autoComplete="off"
      spellCheck={false}
      disabled={!form.setting(of)?.editable}
      value={String(form.value(of))}
      onChange={(e) => form.set(of, e.target.value)}
      error={form.error(of)}
    />
  )
}

/** Text of several lines, such as a certificate. */
export function SettingLines({ form, of, label, help, placeholder }: SettingProps & { placeholder?: string }) {
  return (
    <Field label={label} help={help} error={form.error(of)}>
      {({ id, describedBy, invalid }) => (
        <textarea
          id={id}
          rows={3}
          autoComplete="off"
          spellCheck={false}
          aria-invalid={invalid || undefined}
          aria-describedby={describedBy}
          placeholder={placeholder}
          disabled={!form.setting(of)?.editable}
          value={String(form.value(of))}
          onChange={(e) => form.set(of, e.target.value)}
          className={cx('w-full resize-y rounded-md border bg-bg px-3 py-2 font-mono text-xs placeholder:text-muted/70 disabled:opacity-50', invalid ? 'border-crit' : 'border-line')}
        />
      )}
    </Field>
  )
}

export function SettingNumber({ form, of, label, help }: SettingProps) {
  const setting = form.setting(of)
  return (
    <TextInput
      label={label}
      help={help}
      type="number"
      required
      min={setting?.min ?? undefined}
      max={setting?.max ?? undefined}
      disabled={!setting?.editable}
      value={String(form.value(of))}
      onChange={(e) => form.set(of, e.target.value)}
      error={form.error(of)}
    />
  )
}

export function SettingSelect({ form, of, label, help, options }: SettingProps & { options: Array<{ value: string; label: string }> }) {
  return <Select label={label} help={help} options={options} disabled={!form.setting(of)?.editable} value={String(form.value(of))} onChange={(e) => form.set(of, e.target.value)} error={form.error(of)} />
}

export function SettingCheck({ form, of, label, help }: SettingProps) {
  return <Checkbox label={label} help={help} disabled={!form.setting(of)?.editable} checked={form.value(of) === true} onChange={(e) => form.set(of, e.target.checked)} />
}

/** A saved secret is never shown: typing replaces it. */
export function SettingSecret({ form, of, label, help }: SettingProps) {
  const setting = form.setting(of)
  return (
    <PasswordInput
      label={label}
      help={help}
      autoComplete="off"
      placeholder={setting?.set ? 'Saved. Type to replace it' : undefined}
      disabled={!setting?.editable}
      value={String(form.value(of))}
      onChange={(e) => form.set(of, e.target.value)}
      error={form.error(of)}
    />
  )
}
