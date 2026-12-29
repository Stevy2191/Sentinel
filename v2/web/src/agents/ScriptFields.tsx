import { Link } from 'react-router'
import type { DeviceOffer } from '../devices/offers'
import type { DeviceValue } from '../devices/ports'
import { helpPath } from '../help/data'
import { Checkbox } from '../ui'
import { CopyLine } from './CopyLine'
import { failedScripts, sayCheck, scriptFolder } from './scripts'

interface Props {
  host: string
  windows: boolean
  /** Checks of its scripts that nobody watches yet. */
  offers: DeviceOffer[]
  values: DeviceValue[]
  picked: ReadonlySet<string>
  onPick: (name: string, on: boolean) => void
}

/** What the scripts on a server say, and how to add one. */
export function ScriptFields({ host, windows, offers, values, picked, onPick }: Props) {
  const failed = failedScripts(values)
  const any = values.some((v) => v.metric === 'script_check')
  return (
    <div className="space-y-4 text-sm">
      {offers.length > 0 ? (
        <fieldset className="grid gap-3">
          <legend className="mb-3 text-muted">What the scripts on {host} say now. Choose which ones to watch.</legend>
          {offers.map((o) => (
            <Checkbox key={o.instance} label={o.name} help={sayCheck(values.find((v) => v.metric === o.metric && v.instance === o.instance))} checked={picked.has(o.instance)} onChange={(e) => onPick(o.instance, e.target.checked)} />
          ))}
        </fieldset>
      ) : (
        <p>{any ? 'Everything that the scripts here say is watched already.' : 'No script on this server says anything yet.'}</p>
      )}
      {failed.length > 0 && (
        <div role="alert" className="rounded-lg border border-warn/40 px-4 py-3">
          <p className="font-semibold">Not every script worked</p>
          <ul className="mt-1 list-disc pl-5">
            {failed.map(({ name, why }) => (
              <li key={name} className="break-words">
                {name}: {why}
              </li>
            ))}
          </ul>
        </div>
      )}
      <div className="grid gap-3 border-t border-line pt-4">
        <p>
          <strong className="font-semibold">To add one,</strong> put a script in this folder on the server itself. The agent runs it once a minute, and it is listed here a minute later.
        </p>
        <CopyLine text={scriptFolder(windows)} />
        <p>Each line that it prints is a check: 0 for OK, 1 for a warning, 2 for critical, then a name, numbers for a graph or -, and a text.</p>
        <CopyLine text={'0 "Backup age" hours=7 The last backup is 7 hours old'} />
        <p>
          <Link to={helpPath('own-scripts')} className="text-brand hover:underline">
            Examples, and what a script may do
          </Link>
        </p>
      </div>
    </div>
  )
}
