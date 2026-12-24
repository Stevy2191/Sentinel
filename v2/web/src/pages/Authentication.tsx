import { useState, type ReactNode } from 'react'
import { Link } from 'react-router'
import { MIN_PASSWORD } from '../auth/password'
import { can, useMe } from '../auth/session'
import { SettingCheck, SettingSelect } from '../settings/fields'
import { MicrosoftCard, MicrosoftGroupDialog, type MicrosoftGroup } from '../settings/Microsoft'
import { SettingsPage } from '../settings/SettingsPage'
import { Card } from '../ui'

const IDLE = 'security.session_idle_minutes'
const BREACHED = 'security.breached_password_check_online'
const MICROSOFT = ['microsoft.tenant_id', 'microsoft.client_id', 'microsoft.client_secret']
const TIMES = [
  [15, '15 minutes'],
  [30, '30 minutes'],
  [60, '1 hour'],
  [240, '4 hours'],
  [480, '8 hours'],
  [1440, '1 day'],
  [10080, '7 days'],
  [0, 'Never, only after 30 days'],
] as const

/** How people prove who they are. The rules are fixed; two things around
 * them can be chosen. */
export function Authentication() {
  const me = useMe()
  const people = can(me, 'users.manage')
  const [group, setGroup] = useState<MicrosoftGroup | null | undefined>()
  return (
    <>
      <SettingsPage title="Authentication" detail="How people sign in." keys={[IDLE, BREACHED, ...MICROSOFT]}>
        {(form) => {
          const idle = String(form.setting(IDLE)?.value)
          const times: Array<{ value: string; label: string }> = TIMES.map(([m, label]) => ({ value: String(m), label }))
          if (!times.some((t) => t.value === idle)) times.push({ value: idle, label: `${idle} minutes` })
          return (
            <div className="grid items-start gap-4 xl:grid-cols-2">
              <div className="space-y-4">
                <Card
                  title="Local accounts"
                  actions={
                    people && (
                      <Link to="/admin/users" className="text-brand hover:underline">
                        Users and roles
                      </Link>
                    )
                  }
                >
                  <Facts>
                    <Fact name="Password">At least {MIN_PASSWORD} characters, not a known breached one, not one of the last 5</Fact>
                    <Fact name="Lockout">10 wrong passwords in a row, then 15 minutes</Fact>
                    <Fact name="Forgotten">A link by email, or a new password from whoever manages users</Fact>
                  </Facts>
                  <div className="mt-4 border-t border-line pt-4">
                    <SettingCheck
                      form={form}
                      of={BREACHED}
                      label="Check new passwords online"
                      help="Asks Have I Been Pwned, which only sees the first 5 characters of a hash, never the password. Turn it off on a server without internet; a list you loaded is still used."
                    />
                  </div>
                </Card>
                {me.access.admin && <MicrosoftCard form={form} onGroup={setGroup} />}
              </div>
              <div className="space-y-4">
                <Card title="Second step" detail="Always on, for everyone">
                  <Facts>
                    <Fact name="Ways">Authenticator app or passkey</Fact>
                    <Fact name="Spare">10 recovery codes, each works once</Fact>
                    <Fact name="Lockout">5 wrong codes in a row, then 15 minutes</Fact>
                    <Fact name="Asked again">Before changes to users, settings and passwords, after 5 minutes</Fact>
                  </Facts>
                </Card>
                <Card title="Staying signed in">
                  <SettingSelect form={form} of={IDLE} label="Sign people out when they do nothing for" options={times} help="Everyone signs in again after 30 days." />
                </Card>
              </div>
            </div>
          )
        }}
      </SettingsPage>
      {group !== undefined && <MicrosoftGroupDialog group={group} onClose={() => setGroup(undefined)} />}
    </>
  )
}

function Facts({ children }: { children: ReactNode }) {
  return <dl className="grid grid-cols-[7rem_1fr] gap-x-4 gap-y-2 text-sm">{children}</dl>
}

function Fact({ name, children }: { name: string; children: ReactNode }) {
  return (
    <>
      <dt className="text-muted">{name}</dt>
      <dd>{children}</dd>
    </>
  )
}
