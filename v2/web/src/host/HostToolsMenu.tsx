import { Link } from 'react-router'
import { Button, MENU_ITEM, Popover } from '../ui'
import type { PopoverProps } from '../ui/Popover'
import { rdpFile, sshLink, type Host } from './host'
import type { HostToolset } from './host-tools'
import { OpenSite } from './OpenSite'

/** Check now, and the rest of what can be run against the host in a menu.
 * What came of it is in `ToolResult`. */
export function HostToolsMenu({ host, tools, align }: { host: Host; tools: HostToolset; align?: PopoverProps['align'] }) {
  const { run, target, check, trace, snmp, site, ssh, desktop, map } = tools
  const off = run.isPending || !target
  return (
    <>
      {site && <OpenSite host={host} />}
      {check && (
        <Button busy={run.isPending && run.variables === 'check'} disabled={run.isPending} onClick={() => run.mutate('check')}>
          Check now
        </Button>
      )}
      {(trace || snmp || ssh || desktop || map) && (
        <Popover label="Tools" title="Tools for this host" align={align}>
          {(close) => {
            const start = (what: 'ping' | 'traceroute' | 'snmp') => () => {
              close()
              run.mutate(what)
            }
            return (
              <ul>
                {trace && (
                  <>
                    <li>
                      <button type="button" className={MENU_ITEM} disabled={off} onClick={start('ping')}>
                        Ping
                      </button>
                    </li>
                    <li>
                      <button type="button" className={MENU_ITEM} disabled={off} onClick={start('traceroute')}>
                        Traceroute
                      </button>
                    </li>
                  </>
                )}
                {snmp && (
                  <li>
                    <button type="button" className={MENU_ITEM} disabled={off} onClick={start('snmp')}>
                      SNMP test
                    </button>
                  </li>
                )}
                {ssh && (
                  <>
                    <li>
                      <a href={sshLink(ssh)} className={MENU_ITEM} title="Opens the SSH app of your computer, if it has one" onClick={close}>
                        Open SSH
                      </a>
                    </li>
                    <li>
                      <button
                        type="button"
                        className={MENU_ITEM}
                        onClick={() => {
                          close()
                          tools.copySsh()
                        }}
                      >
                        Copy SSH command
                      </button>
                    </li>
                  </>
                )}
                {desktop && (
                  <li>
                    <a href={`data:application/x-rdp;charset=utf-8,${encodeURIComponent(rdpFile(desktop))}`} download={`${host.name}.rdp`} className={MENU_ITEM} onClick={close}>
                      Remote Desktop file
                    </a>
                  </li>
                )}
                {map && (
                  <li>
                    <Link to={`/map?folder=${map}&host=${host.id}`} className={MENU_ITEM}>
                      Show on map
                    </Link>
                  </li>
                )}
              </ul>
            )
          }}
        </Popover>
      )}
    </>
  )
}
