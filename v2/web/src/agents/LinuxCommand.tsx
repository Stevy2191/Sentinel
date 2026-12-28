import { useState } from 'react'
import { cx } from '../ui'
import { CopyLine } from './CopyLine'
import { withoutSudo } from './agents'

const HOW = [
  { sudo: true, label: 'With sudo' },
  { sudo: false, label: 'Without sudo' },
]

/** A command for a Linux server, written with sudo, which the reader can take
 * out. `root`: it starts without. `noCurl`: the same for a system without curl. */
export function LinuxCommand({ text, noCurl, root = false, main }: { text: string; noCurl?: string; root?: boolean; main?: boolean }) {
  const [sudo, setSudo] = useState(!root)
  const line = (command: string) => (sudo ? command : withoutSudo(command))
  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <div role="group" aria-label="How you run it" className="flex gap-1">
          {HOW.map((h) => (
            <button
              key={h.label}
              type="button"
              aria-pressed={h.sudo === sudo}
              onClick={() => setSudo(h.sudo)}
              className={cx('h-8 rounded-md px-3 text-sm', h.sudo === sudo ? 'bg-primary text-on-primary' : 'border border-line bg-raised hover:bg-raised/70')}
            >
              {h.label}
            </button>
          ))}
        </div>
        <p className="text-muted">Signed in as root, as on Proxmox VE? Choose “Without sudo”.</p>
      </div>
      <CopyLine main={main} text={line(text)} />
      {noCurl && (
        <details>
          <summary className="cursor-pointer text-muted">It says that curl is not found?</summary>
          <div className="mt-2 space-y-2">
            <p>Small systems such as Debian may not have it. Run this instead:</p>
            <CopyLine text={line(noCurl)} />
          </div>
        </details>
      )}
    </div>
  )
}
