import { Field } from '../ui'

/** A key in the form of a file: too long for one line. */
export function PrivateKey({ saved, value, onChange, error }: { saved?: { secrets_set: string[]; public_key?: string | null }; value: string; onChange: (key: string) => void; error?: string }) {
  const has = saved?.secrets_set.includes('private_key') ?? false
  return (
    <div className="space-y-2">
      <Field label="Private key" required={!has} error={error}>
        {({ id, describedBy, invalid }) => (
          <textarea id={id} rows={4} spellCheck={false} autoComplete="off" required={!has} aria-invalid={invalid || undefined} aria-describedby={describedBy} value={value} onChange={(e) => onChange(e.target.value)} placeholder={has ? 'Saved, hidden' : '-----BEGIN OPENSSH PRIVATE KEY-----'} className="w-full resize-none rounded-md border border-line bg-bg px-3 py-2 font-mono text-xs placeholder:text-muted/70" />
        )}
      </Field>
      {saved?.public_key && value === '' && <p className="break-all font-mono text-xs text-muted">{saved.public_key}</p>}
    </div>
  )
}
