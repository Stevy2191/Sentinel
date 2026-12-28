import { useCallback, useState, type ReactNode } from 'react'
import { ApiError } from '../api/client'
import { useStepUp } from '../auth/step-up'
import { Button, Modal } from '../ui'
import { MeetDeviceContext, type MeetDevice } from './meet-device'

interface Waiting {
  device: Record<string, string>
  yes: () => void
  no: () => void
}

/** Holds the question whether a device may get your password. */
export function MeetDeviceProvider({ children }: { children: ReactNode }) {
  const guard = useStepUp()
  const [waiting, setWaiting] = useState<Waiting | null>(null)
  const meet = useCallback(
    async (request: (deviceKey?: string) => Promise<unknown>) => {
      let device: Record<string, string>
      try {
        return await guard(() => request())
      } catch (e) {
        if (!(e instanceof ApiError && e.code === 'unknown_device')) throw e
        device = e.fields
      }
      await new Promise<void>((yes, no) => setWaiting({ device, yes, no: () => no(new Error('Nothing was sent to the device.')) }))
      return guard(() => request(device.fingerprint))
    },
    [guard],
  ) as MeetDevice
  const close = () => {
    // Also runs after a yes; then there is nothing to cancel.
    waiting?.no()
    setWaiting(null)
  }
  const device = waiting?.device
  return (
    <MeetDeviceContext.Provider value={meet}>
      {children}
      <Modal
        open={waiting !== null}
        onClose={close}
        title={device?.changed === 'true' ? `${device.host} has a new SSH key` : `First sign-in to ${device?.host}`}
        footer={
          <>
            <Button onClick={close}>Cancel</Button>
            <Button
              variant="primary"
              onClick={() => {
                waiting?.yes()
                setWaiting(null)
              }}
            >
              It’s the right device
            </Button>
          </>
        }
      >
        <div className="space-y-4 text-sm">
          <p>{device?.changed === 'true' ? 'You signed in to another device here before. That is normal after a replacement or a factory reset. Otherwise somebody may be in between.' : 'You have not signed in to this device from Sentinel before. Make sure it is yours, because this sends it your sign-in.'}</p>
          <dl className="grid gap-x-4 gap-y-1 sm:grid-cols-[6rem_minmax(0,1fr)]">
            <dt className="text-muted">Address</dt>
            <dd className="break-all">{device?.address}</dd>
            <dt className="text-muted">SSH key</dt>
            <dd className="break-all font-mono text-[13px]">{device?.fingerprint}</dd>
          </dl>
          <p className="text-muted">Sentinel remembers your answer until the key changes.</p>
        </div>
      </Modal>
    </MeetDeviceContext.Provider>
  )
}
