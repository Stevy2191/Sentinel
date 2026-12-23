import { fieldError } from '../api/field-error'
import { Field, Select, TextInput, cx } from '../ui'
import { CHECK_MODES, type CheckMode } from './host'
import type { HostDraft } from './host-draft'

interface HostFieldsProps {
  value: HostDraft
  onChange: (value: HostDraft) => void
  /** Of the last save, for messages at the fields. */
  error: unknown
}

/** What makes a host: name, address and how to tell it is up. The rest is
 * under Advanced. */
export function HostFields({ value, onChange, error }: HostFieldsProps) {
  const set = (part: Partial<HostDraft>) => onChange({ ...value, ...part })
  const linkError = fieldError(error, 'links')
  // A wrong value in the fold must not hide.
  const inFold = ['addresses', 'check_target', 'links', 'notes'].some((f) => fieldError(error, f))
  return (
    <div className="space-y-4">
      <TextInput label="Name" required value={value.name} onChange={(e) => set({ name: e.target.value })} error={fieldError(error, 'name')} placeholder="core-sw-01" />
      <div className="grid gap-4 sm:grid-cols-2">
        <TextInput label="IP address" value={value.address} onChange={(e) => set({ address: e.target.value })} error={fieldError(error, 'address')} placeholder="10.20.0.2" />
        <TextInput label="DNS name" value={value.dns_name} onChange={(e) => set({ dns_name: e.target.value })} error={fieldError(error, 'dns_name')} placeholder="core-sw-01.example.org" />
      </div>
      <div className="grid gap-4 sm:grid-cols-2">
        <Select
          label="It is up when"
          value={value.check_mode}
          onChange={(e) => set({ check_mode: e.target.value as CheckMode })}
          // Sentinel's own host has a check no other host can have.
          options={value.check_mode === 'self' ? [{ value: 'self', label: 'Sentinel reports on itself' }] : [
            { value: 'icmp', label: 'it answers a ping' },
            { value: 'tcp', label: 'a port answers' },
            { value: 'none', label: 'no host check' },
            ...(value.check_mode === 'agent' ? [{ value: 'agent', label: 'its agent reports in' }] : []),
          ].filter((o) => o.value === 'agent' || CHECK_MODES.some((m) => m.value === o.value))}
          help={value.check_mode === 'none' ? 'For something that only holds services, such as a website.' : undefined}
          error={fieldError(error, 'check_mode')}
        />
        {value.check_mode === 'tcp' && (
          <TextInput label="Port" required inputMode="numeric" value={value.check_port} onChange={(e) => set({ check_port: e.target.value })} error={fieldError(error, 'check_port')} placeholder="22" />
        )}
      </div>
      <details open={inFold || undefined} className="rounded-lg border border-line px-4 py-3">
        <summary className="cursor-pointer text-sm font-medium">Advanced</summary>
        <div className="mt-4 space-y-4">
          {value.address.trim() && value.dns_name.trim() && value.check_mode !== 'none' && (
            <Select
              label="Check it by"
              value={value.check_target}
              onChange={(e) => set({ check_target: e.target.value as HostDraft['check_target'] })}
              options={[
                { value: 'address', label: 'IP address' },
                { value: 'dns_name', label: 'DNS name, looked up each time' },
              ]}
              error={fieldError(error, 'check_target')}
            />
          )}
          <TextInput
            label="More addresses"
            value={value.addresses}
            onChange={(e) => set({ addresses: e.target.value })}
            help="Its other interfaces, separated by commas."
            error={fieldError(error, 'addresses')}
          />
          <Area label="Notes" value={value.notes} onChange={(notes) => set({ notes })} help="Markdown works: **bold**, lists, [links](https://example.org)." error={fieldError(error, 'notes')} />
          <Area label="Links" value={value.links} onChange={(links) => set({ links })} help="One on each line: the address, then a name if you like." placeholder="https://support.example.org/case/12 Vendor case" error={linkError} mono />
        </div>
      </details>
    </div>
  )
}

interface AreaProps {
  label: string
  value: string
  onChange: (value: string) => void
  help: string
  error?: string
  placeholder?: string
  mono?: boolean
}

function Area({ label, value, onChange, help, error, placeholder, mono }: AreaProps) {
  return (
    <Field label={label} help={help} error={error}>
      {({ id, describedBy, invalid }) => (
        <textarea
          id={id}
          rows={3}
          value={value}
          placeholder={placeholder}
          onChange={(e) => onChange(e.target.value)}
          aria-invalid={invalid || undefined}
          aria-describedby={describedBy}
          className={cx('w-full rounded-md border bg-bg px-3 py-2 text-sm placeholder:text-muted/70', mono && 'font-mono text-xs', invalid ? 'border-crit' : 'border-line')}
        />
      )}
    </Field>
  )
}
