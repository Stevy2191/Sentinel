import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import type { EffectiveSetting } from '../api/types'
import { settingName, settingText } from '../inventory/settings'
import { HeartbeatCard } from '../settings/HeartbeatCard'
import { SettingCheck, SettingNumber, SettingSelect, SettingText } from '../settings/fields'
import type { SettingsForm } from '../settings/form'
import { MailFields } from '../settings/MailFields'
import { SettingsPage } from '../settings/SettingsPage'
import { TestMail } from '../settings/TestMail'
import { TimePeriods } from '../settings/TimePeriods'
import { Button, Card } from '../ui'

const RETENTION = [
  ['retention.metrics_raw_days', 'Every measurement'],
  ['retention.metrics_5m_days', '5-minute averages'],
  ['retention.metrics_1h_days', 'Hourly averages'],
  ['retention.state_history_days', 'State changes'],
  ['retention.delivery_log_days', 'Sent messages (delivery log)'],
  ['retention.device_configs_days', 'Old configurations of devices'],
] as const
const CONCURRENCY = [
  ['scheduler.concurrency_icmp', 'Pings'],
  ['scheduler.concurrency_tcp', 'Port checks'],
  ['scheduler.concurrency_http', 'Website and certificate checks'],
  ['scheduler.concurrency_dns', 'DNS and domain checks'],
  ['scheduler.concurrency_snmp', 'Devices read over SNMP'],
  ['scheduler.concurrency_latency', 'Latency targets'],
] as const
const MAIL = ['smtp.host', 'smtp.port', 'smtp.security', 'smtp.username', 'smtp.password', 'smtp.from']
const ALERTS = [
  ['alerts.digest_seconds', 'Seconds between two messages'],
  ['alerts.storm_messages', 'Messages in 10 minutes'],
] as const
const KEYS = ['changes.review_all', 'general.server_name', 'general.external_url', 'look.theme', 'look.fun', 'look.eye', 'maps.tiles', 'maps.tiles_url', 'maps.tiles_credit', 'maps.search', 'maps.search_url', ...ALERTS.map(([k]) => k), 'alerts.ack_link_hours', 'alerts.jokes', 'tools.targets', ...MAIL, 'heartbeat.url', ...RETENTION.map(([k]) => k), ...CONCURRENCY.map(([k]) => k)]

/** Everything about the server itself, on one page. */
export function Settings() {
  return (
    <SettingsPage title="Settings" detail="Everything about this server, on one page." keys={KEYS}>
      {(form) => (
        <>
          <div className="grid items-start gap-4 xl:grid-cols-2">
            <div className="space-y-4">
              <Card title="General">
                <div className="space-y-4">
                  <SettingText form={form} of="general.server_name" label="Server name" help="In the browser tab and in messages." />
                  <SettingText
                    form={form}
                    of="general.external_url"
                    type="url"
                    label="Address people use"
                    placeholder="https://monitor.example.org"
                    help="For links in emails. Passkeys belong to the name in it: after a change, people add theirs again."
                  />
                </div>
              </Card>
              <Mail form={form} />
              <Card title="Many alerts at once" detail="For each address">
                <div className="grid gap-4 sm:grid-cols-2">
                  {ALERTS.map(([key, label]) => (
                    <SettingNumber key={key} form={form} of={key} label={label} />
                  ))}
                </div>
                <p className="mt-3 text-sm text-muted">What comes up in between arrives as one message. After that many messages, one comes every 5 minutes, except for a new Disaster.</p>
              </Card>
              <Card title="Acknowledge from a message">
                <SettingNumber form={form} of="alerts.ack_link_hours" label="Hours the link works" help="0 leaves the link out." />
              </Card>
              <HeartbeatCard form={form} />
            </div>
            <div className="space-y-4">
              <Card title="How long data is kept" detail="In days">
                <div className="grid gap-4 sm:grid-cols-2">
                  {RETENTION.map(([key, label]) => (
                    <SettingNumber key={key} form={form} of={key} label={label} />
                  ))}
                </div>
                <p className="mt-3 text-sm text-muted">Daily averages, problems and the audit log are kept for good.</p>
              </Card>
              <Card title="Look">
                <div className="space-y-4">
                  <SettingSelect
                    form={form}
                    of="look.theme"
                    label="Theme for everyone"
                    help="People can pick their own in Your profile."
                    options={[
                      { value: 'dark', label: 'Dark' },
                      { value: 'light', label: 'Light' },
                      { value: 'system', label: 'Follow each computer' },
                    ]}
                  />
                  <SettingCheck form={form} of="look.fun" label="Jokes" help="Beside page titles, in empty lists and a few hidden places. Never in the facts of a problem or in reports. People can pick for themselves." />
                  <SettingCheck form={form} of="alerts.jokes" label="Jokes in alerts" help="One funny line at the end, after the facts. Never on a Disaster, in a text message, a ticket or a report." />
                  <SettingCheck form={form} of="look.eye" label="Living eye" help="The eye on the sign-in page burns, looks around and reacts as people sign in. The one in the logo moves a little too. Off: both stand still." />
                </div>
              </Card>
              <Background form={form} />
              <Card title="Changes">
                <SettingCheck form={form} of="changes.review_all" label="Review every change" help="Changes of folders, rules, tags, host groups, time periods and alerting wait until somebody activates them. Hosts can still be added and changed directly." />
              </Card>
              <Card title="Network tools">
                <SettingText form={form} of="tools.targets" label="Port and certificate checks may also ask" placeholder="10.20.0.0/16, *.example.org" help="Addresses, networks and DNS names. Hosts in Sentinel can always be asked." />
              </Card>
              <TimePeriods />
              <Defaults />
            </div>
          </div>
          <details className="rounded-xl border border-line bg-surface p-5">
            <summary className="cursor-pointer font-semibold">Advanced</summary>
            <h3 className="mt-4 text-sm font-medium">Most checks running at once</h3>
            <p className="mb-3 mt-1 text-sm text-muted">Raise one only when System health shows checks running late.</p>
            <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
              {CONCURRENCY.map(([key, label]) => (
                <SettingNumber key={key} form={form} of={key} label={label} />
              ))}
            </div>
          </details>
        </>
      )}
    </SettingsPage>
  )
}

/** What the map of the sites stands on, and who finds addresses for it. */
function Background({ form }: { form: SettingsForm }) {
  const from = form.value('maps.tiles')
  const search = form.value('maps.search')
  return (
    <Card title="Map of the sites">
      <div className="space-y-4">
        <SettingSelect
          form={form}
          of="maps.tiles"
          label="Background"
          help={from === 'openstreetmap' ? 'OpenStreetMap then sees the address of whoever looks, the area on screen and the name of this server.' : undefined}
          options={[
            { value: 'off', label: 'None' },
            { value: 'openstreetmap', label: 'Streets from OpenStreetMap' },
            { value: 'own', label: 'Your own map server' },
          ]}
        />
        {from === 'own' && (
          <>
            <SettingText form={form} of="maps.tiles_url" label="Address of its pictures" placeholder="https://maps.example.org/{z}/{x}/{y}.png" />
            <SettingText form={form} of="maps.tiles_credit" label="Credit" help="Shown on the map. Most maps ask for one." />
          </>
        )}
        <SettingSelect
          form={form}
          of="maps.search"
          label="Address search"
          help={search === 'openstreetmap' ? 'OpenStreetMap gets the address of a site when someone chooses Search beside it, never by itself.' : undefined}
          options={[
            { value: 'off', label: 'Off' },
            { value: 'openstreetmap', label: 'OpenStreetMap' },
            { value: 'own', label: 'Your own search server' },
          ]}
        />
        {search === 'own' && <SettingText form={form} of="maps.search_url" label="Address of the search" placeholder="https://nominatim.example.org/search" help="A server that runs Nominatim." />}
      </div>
    </Card>
  )
}

function Mail({ form }: { form: SettingsForm }) {
  const [testing, setTesting] = useState(false)
  const mayTest = form.setting('smtp.host')?.editable
  // A test uses the saved settings.
  const missing = form.changed(MAIL) ? 'Save your changes first.' : form.setting('smtp.host')?.value ? null : 'Add a mail server and save first.'
  return (
    <Card title="Mail" detail="For invitations and forgotten passwords">
      <div className="space-y-4">
        <MailFields form={form} />
        {mayTest && (
          <div className="flex flex-wrap items-center gap-3">
            <Button disabled={missing !== null} aria-describedby={missing ? 'test-mail-missing' : undefined} onClick={() => setTesting(true)}>
              Send a test email…
            </Button>
            {missing && (
              <p id="test-mail-missing" className="text-sm text-muted">
                {missing}
              </p>
            )}
          </div>
        )}
        {!mayTest && <p className="text-sm text-muted">Only an Administrator can change the mail server and the address people use, because password reset links go through them.</p>}
      </div>
      {testing && <TestMail onClose={() => setTesting(false)} />}
    </Card>
  )
}

/** What every host starts from. Shown here, changed on the folder. */
function Defaults() {
  const settings = useQuery({ queryKey: ['folders', 1, 'settings'], queryFn: ({ signal }) => api<EffectiveSetting[]>('GET', '/folders/1/settings', undefined, signal), staleTime: 60_000 })
  if (!settings.data) return null
  return (
    <Card
      title="What every host starts from"
      actions={
        <Link to="/config/folders" className="text-brand hover:underline">
          Change on All hosts
        </Link>
      }
    >
      <dl className="grid grid-cols-[minmax(0,1fr)_auto] gap-x-4 gap-y-2 text-sm">
        {settings.data
          .filter((s) => s.key !== 'web.link')
          .map((s) => (
            <div key={s.key} className="contents">
              <dt className="text-muted">{settingName(s.key)}</dt>
              <dd>{settingText(s.key, s.value).replaceAll('_', ' ')}</dd>
            </div>
          ))}
      </dl>
      <p className="mt-3 text-sm text-muted">Folders, rules and single hosts can differ.</p>
    </Card>
  )
}
