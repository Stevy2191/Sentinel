import { useState } from 'react'
import { Button, Checkbox, useToast } from '../ui'

/** New recovery codes, shown this once. */
export function RecoveryCodes({ codes, onDone, action = 'Continue' }: { codes: string[]; onDone: () => void; action?: string }) {
  const [saved, setSaved] = useState(false)
  const toast = useToast()
  const text = `Sentinel recovery codes for ${window.location.host}\nEach code works once, in place of your second step.\n\n${codes.join('\n')}\n`

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text)
      toast.push({ kind: 'success', title: 'Codes copied' })
    } catch {
      toast.push({ kind: 'error', title: 'Could not copy', detail: 'Select the codes and copy them, or download them.' })
    }
  }
  const download = () => {
    const url = URL.createObjectURL(new Blob([text], { type: 'text/plain' }))
    const a = document.createElement('a')
    a.href = url
    a.download = 'sentinel-recovery-codes.txt'
    a.click()
    URL.revokeObjectURL(url)
  }

  return (
    <div className="space-y-4">
      <div>
        <h2 className="font-semibold">Save your recovery codes</h2>
        <p className="mt-1 text-sm text-muted">
          If you lose your phone or passkey, one of these gets you in. Each works once. They are shown only now: print them or keep them in a password manager.
        </p>
      </div>
      <ul aria-label="Recovery codes" className="grid grid-cols-1 gap-x-6 gap-y-1 rounded-lg border border-line bg-bg p-4 font-mono text-sm sm:grid-cols-2">
        {codes.map((c) => (
          <li key={c}>{c}</li>
        ))}
      </ul>
      <div className="flex flex-wrap gap-2">
        <Button size="sm" onClick={() => void copy()}>
          Copy
        </Button>
        <Button size="sm" onClick={download}>
          Download
        </Button>
        <Button size="sm" onClick={() => window.print()}>
          Print
        </Button>
      </div>
      <Checkbox label="I saved these codes" checked={saved} onChange={(e) => setSaved(e.target.checked)} />
      <Button variant="primary" className="w-full" disabled={!saved} onClick={onDone}>
        {action}
      </Button>
    </div>
  )
}
