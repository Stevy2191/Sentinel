import { Link } from 'react-router'
import { Button, buttonClass } from '../ui'
import type { ServiceStatus } from '../status/types'
import { rdpFile, sshLink, type Host } from './host'
import { useHostTools } from './host-tools'
import { OpenSite } from './OpenSite'
import { ToolResult } from './ToolResult'

/** Run something against the host now, from the network map (`onMap`).
 * Its own page and that of a problem have the same in `HostToolsMenu`. */
export function QuickActions({ host, services, onMap }: { host: Host; services: ServiceStatus[] | undefined; onMap?: boolean }) {
  const tools = useHostTools(host, services, onMap)
  const { run, target, check, trace, snmp, site, ssh, desktop, map } = tools
  const busy = (what: string) => run.isPending && run.variables === what
  const off = run.isPending || !target
  if (!check && !trace && !snmp && !site && !ssh && !map) return null
  return (
    <section aria-label="Quick actions" className="grid gap-3">
      <div className="flex flex-wrap gap-2">
        {check && (
          <Button size="sm" variant="primary" busy={busy('check')} disabled={run.isPending} onClick={() => run.mutate('check')}>
            Check now
          </Button>
        )}
        {site && <OpenSite host={host} small />}
        {trace && (
          <>
            <Button size="sm" busy={busy('ping')} disabled={off} onClick={() => run.mutate('ping')}>
              Ping
            </Button>
            <Button size="sm" busy={busy('traceroute')} disabled={off} onClick={() => run.mutate('traceroute')}>
              Traceroute
            </Button>
          </>
        )}
        {snmp && (
          <Button size="sm" busy={busy('snmp')} disabled={off} onClick={() => run.mutate('snmp')}>
            SNMP test
          </Button>
        )}
        {ssh && (
          <>
            <Button size="sm" onClick={tools.copySsh}>
              Copy SSH command
            </Button>
            <a href={sshLink(ssh)} className={buttonClass('secondary', 'sm')} title="Opens the SSH app of your computer, if it has one">
              Open SSH
            </a>
          </>
        )}
        {map && (
          <Link to={`/map?folder=${map}&host=${host.id}`} className={buttonClass('secondary', 'sm')}>
            Show on map
          </Link>
        )}
        {desktop && (
          <a href={`data:application/x-rdp;charset=utf-8,${encodeURIComponent(rdpFile(desktop))}`} download={`${host.name}.rdp`} className={buttonClass('secondary', 'sm')}>
            Remote Desktop file
          </a>
        )}
      </div>
      <ToolResult host={host} tools={tools} />
    </section>
  )
}
