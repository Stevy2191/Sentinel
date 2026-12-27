import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { Link } from 'react-router'
import { Arrivals } from '../agents/Arrivals'
import { WatchCard } from '../agents/WatchCard'
import { installCommand, reachable, rootCommand, useAgents, windowsCommand, type NewToken } from '../agents/agents'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { PageHeader } from '../app/PageHeader'
import { useStepUp } from '../auth/step-up'
import { FormError } from '../feedback/FormError'
import { helpPath } from '../help/data'
import { folderPath, useFolders } from '../inventory/queries'
import { Button, Card, Select, Tabs, buttonClass, useToast } from '../ui'
import { copyText } from '../ui/copy'

type System = 'linux' | 'windows'
const SYSTEMS: { key: System; label: string }[] = [
  { key: 'linux', label: 'Linux' },
  { key: 'windows', label: 'Windows' },
]

const HOURS = 24
/** Enough for a round of servers, and not a key to everything. */
const SEVERAL = 50

/** Shows the command that installs the agent, waits for the server, and then
 * asks what to watch. `back`: to the other things that can be added.
 * `on`: a host that is there already, and gets it. */
export function AddServer({ back, on }: { back: string; on?: { id: number; name: string; folder_id: number } }) {
  const guard = useStepUp()
  const folders = useFolders()
  const [folder, setFolder] = useState('')
  const [several, setSeveral] = useState(false)
  const folderId = on ? String(on.folder_id) : folder || String(folders.data?.[0]?.id ?? '')
  const make = useMutation({
    mutationFn: () => guard(() => api<NewToken>('POST', '/agents/tokens', { name: several ? 'Add several servers' : on ? 'Install the agent' : 'Add a server', folder_id: Number(folderId), host_id: on?.id, max_uses: several ? SEVERAL : 1, hours: HOURS })),
  })
  const made = make.data
  const agents = useAgents(made && 3_000).data
  const arrived = agents?.filter((a) => made && a.token_id === made.id && a.state !== 'revoked') ?? []
  const one = made && !several ? arrived.find((a) => a.host)?.host : undefined
  return (
    <div className="grid gap-5">
      <PageHeader
        title={on ? `Install the agent on ${on.name}` : 'Add a server'}
        actions={
          <Link to={back} className={buttonClass('secondary')}>
            {on ? 'Back to the host' : 'Monitor something else'}
          </Link>
        }
      />
      {made ? (
        <Command made={made} several={several} onAgain={() => make.reset()} />
      ) : (
        <Card title="Install the agent">
          <form
            className="space-y-4"
            onSubmit={(e) => {
              e.preventDefault()
              make.mutate()
            }}
          >
            <p className="text-sm">
              The agent is a small program on the server. It reports the CPU, memory, disks and more to Sentinel, and opens no port.{' '}
              <Link to={helpPath('install-the-agent')} className="text-brand hover:underline">
                What it needs
              </Link>
            </p>
            {on ? (
              <p className="text-sm">The host keeps its history, checks and settings. The checks of the agent come on top.</p>
            ) : (
              <div className="grid gap-4 sm:grid-cols-2 xl:max-w-3xl">
                <Select
                  label="Folder"
                  value={folderId}
                  onChange={(e) => setFolder(e.target.value)}
                  options={(folders.data ?? []).map((f) => ({ value: String(f.id), label: folderPath(f) }))}
                  help="It takes its settings and who gets its alerts from here."
                  error={fieldError(make.error, 'folder_id')}
                />
                <Select
                  label="How many"
                  value={several ? 'several' : 'one'}
                  onChange={(e) => setSeveral(e.target.value === 'several')}
                  options={[
                    { value: 'one', label: 'One server' },
                    { value: 'several', label: `Several, up to ${SEVERAL}` },
                  ]}
                  help={several ? 'The same command for all of them.' : undefined}
                />
              </div>
            )}
            <FormError error={make.error} shown={['folder_id']} />
            <Button variant="primary" type="submit" busy={make.isPending} disabled={!folderId}>
              Show the command
            </Button>
          </form>
        </Card>
      )}
      {made && <Arrivals agents={arrived} several={several} />}
      {one && <WatchCard key={one.id} host={one} onAnother={on ? undefined : () => make.reset()} />}
    </div>
  )
}

function CopyLine({ text, main }: { text: string; main?: boolean }) {
  const toast = useToast()
  return (
    <div className="flex flex-wrap items-center gap-2">
      <code className="min-w-0 flex-1 basis-64 select-all break-all rounded-md border border-line bg-bg px-3 py-2 text-xs">{text}</code>
      <Button
        variant={main ? 'primary' : 'secondary'}
        onClick={() => void copyText(text).then((done) => toast.push(done ? { kind: 'success', title: 'Command copied' } : { kind: 'error', title: 'Could not copy', detail: 'Select the command and copy it.' }))}
      >
        Copy
      </Button>
    </div>
  )
}

function Command({ made, several, onAgain }: { made: NewToken; several: boolean; onAgain: () => void }) {
  const [system, setSystem] = useState<System>('linux')
  const address = made.address ?? window.location.origin
  return (
    <Card title="Run this on the server" detail={several ? `Works for ${made.max_uses} servers, for ${HOURS} hours` : `Works once, for ${HOURS} hours`}>
      <div className="space-y-3 text-sm">
        <Tabs label="System of the server" items={SYSTEMS} value={system} onChange={setSystem}>
          {system === 'windows' ? (
            <div className="space-y-3">
              <p>
                Right-click <strong className="font-semibold">PowerShell</strong> on the server, choose <strong className="font-semibold">Run as administrator</strong>, and paste this:
              </p>
              <CopyLine main text={windowsCommand(address, made.token)} />
            </div>
          ) : (
            <div className="space-y-3">
              <CopyLine main text={installCommand(address, made.token)} />
              <details>
                <summary className="cursor-pointer text-muted">It says that curl or sudo is not found?</summary>
                <div className="mt-2 space-y-2">
                  <p>Small systems such as Debian and Proxmox VE may not have them. Sign in as root and run this instead:</p>
                  <CopyLine text={rootCommand(address, made.token)} />
                </div>
              </details>
            </div>
          )}
        </Tabs>
        {!reachable(address) && (
          <p role="alert" className="rounded-lg bg-warn/15 px-4 py-3">
            <strong className="font-semibold">This will not work yet:</strong> the agent only speaks https, and {address} is not. Set up https first (
            <Link to={helpPath('reverse-proxy')} className="text-brand hover:underline">
              how to
            </Link>
            ), then put that address in{' '}
            <Link to="/admin/settings" className="text-brand hover:underline">
              Settings
            </Link>
            .
          </p>
        )}
        <p className="text-muted">
          Keep it to yourself: whoever has it can add a server. It is not shown again, but you can always make a new one.{' '}
          <button type="button" onClick={onAgain} className="text-brand hover:underline">
            Make a new one
          </button>
        </p>
      </div>
    </Card>
  )
}
