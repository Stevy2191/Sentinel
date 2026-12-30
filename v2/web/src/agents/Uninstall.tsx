import type { ReactNode } from 'react'
import { LinuxCommand } from './LinuxCommand'
import { uninstallCommand } from './agents'

/** How an agent is taken off its server. */
export function Uninstall({ os, osName, children }: { os: string; osName: string; children: ReactNode }) {
  return (
    <div className="space-y-2">
      <p>{children}</p>
      {os === 'windows' ? (
        <p>
          On the server, open <strong>Settings &gt; Apps</strong> and uninstall <strong>Sentinel Agent</strong>.
        </p>
      ) : (
        <LinuxCommand text={uninstallCommand(osName)} />
      )}
    </div>
  )
}
