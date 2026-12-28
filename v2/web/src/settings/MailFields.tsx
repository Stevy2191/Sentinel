import { SettingNumber, SettingSecret, SettingSelect, SettingText } from './fields'
import type { SettingsForm } from './form'

/** The mail server. */
export function MailFields({ form }: { form: SettingsForm }) {
  return (
    <>
      <div className="grid gap-4 sm:grid-cols-[1fr_7rem]">
        <SettingText form={form} of="smtp.host" label="Mail server" placeholder="mail.example.org" />
        <SettingNumber form={form} of="smtp.port" label="Port" />
      </div>
      <SettingSelect
        form={form}
        of="smtp.security"
        label="Encryption"
        options={[
          { value: 'starttls', label: 'STARTTLS (usually port 587)' },
          { value: 'tls', label: 'TLS from the start (usually port 465)' },
          { value: 'none', label: 'None (only for a relay on your own network)' },
        ]}
      />
      <SettingText form={form} of="smtp.from" label="Sender" placeholder="Sentinel <sentinel@example.org>" />
      <div className="grid gap-4 sm:grid-cols-2">
        <SettingText form={form} of="smtp.username" label="User name" help="If the server wants one." />
        <SettingSecret form={form} of="smtp.password" label="Password" />
      </div>
    </>
  )
}
