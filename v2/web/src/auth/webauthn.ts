// Passkeys: the browser's WebAuthn calls with the server's JSON (binary
// values travel as base64url). See docs/dev/passkeys.md.
import { api } from '../api/client'

export interface Ceremony {
  ceremony: string
  options: { publicKey: Record<string, unknown> }
}

export function fromBase64Url(text: string): ArrayBuffer {
  const raw = atob(text.replace(/-/g, '+').replace(/_/g, '/'))
  const bytes = new Uint8Array(raw.length)
  for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i)
  return bytes.buffer
}

export function toBase64Url(data: ArrayBuffer): string {
  let raw = ''
  for (const b of new Uint8Array(data)) raw += String.fromCharCode(b)
  return btoa(raw).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')
}

interface JsonDescriptor {
  id: string
  type: 'public-key'
  transports?: AuthenticatorTransport[]
}

const descriptors = (list: unknown): PublicKeyCredentialDescriptor[] | undefined =>
  Array.isArray(list) ? (list as JsonDescriptor[]).map((d) => ({ ...d, id: fromBase64Url(d.id) })) : undefined

/** Whether this browser can use passkeys at this address. */
export function passkeysSupported(): boolean {
  return window.isSecureContext && 'PublicKeyCredential' in window
}

/** The user closed the browser's passkey window, or it timed out. */
export class PasskeyCancelled extends Error {
  constructor() {
    super('The passkey was not used. Try again, or use another way to sign in.')
  }
}

async function ask<T>(prompt: () => Promise<Credential | null>): Promise<T> {
  let credential: Credential | null
  try {
    credential = await prompt()
  } catch (e) {
    if (e instanceof DOMException && e.name === 'InvalidStateError') {
      throw new Error('This device already has a passkey for your account.')
    }
    if (e instanceof DOMException && e.name === 'SecurityError') {
      throw new Error('Passkeys do not work at this address. Open Sentinel at its own address, over HTTPS.')
    }
    throw new PasskeyCancelled()
  }
  if (!credential) throw new PasskeyCancelled()
  return credential as unknown as T
}

/** Makes a passkey on this device; the answer goes to `register/finish`. */
export async function createPasskey({ options }: Ceremony) {
  const pk = options.publicKey as Record<string, unknown> & { challenge: string; user: { id: string } }
  const made = await ask<PublicKeyCredential & { response: AuthenticatorAttestationResponse }>(() =>
    navigator.credentials.create({
      publicKey: {
        ...pk,
        challenge: fromBase64Url(pk.challenge),
        user: { ...pk.user, id: fromBase64Url(pk.user.id) },
        excludeCredentials: descriptors(pk.excludeCredentials),
      } as unknown as PublicKeyCredentialCreationOptions,
    }),
  )
  return {
    id: made.id,
    rawId: toBase64Url(made.rawId),
    type: made.type,
    response: {
      attestationObject: toBase64Url(made.response.attestationObject),
      clientDataJSON: toBase64Url(made.response.clientDataJSON),
      transports: made.response.getTransports?.() ?? [],
    },
    extensions: {},
  }
}

/** Signs a challenge with a passkey; the answer goes to a `.../finish`. */
export async function signWithPasskey({ options }: Ceremony) {
  const pk = options.publicKey as Record<string, unknown> & { challenge: string }
  const got = await ask<PublicKeyCredential & { response: AuthenticatorAssertionResponse }>(() =>
    navigator.credentials.get({
      publicKey: {
        ...pk,
        challenge: fromBase64Url(pk.challenge),
        allowCredentials: descriptors(pk.allowCredentials),
      } as unknown as PublicKeyCredentialRequestOptions,
    }),
  )
  return {
    id: got.id,
    rawId: toBase64Url(got.rawId),
    type: got.type,
    response: {
      authenticatorData: toBase64Url(got.response.authenticatorData),
      clientDataJSON: toBase64Url(got.response.clientDataJSON),
      signature: toBase64Url(got.response.signature),
      userHandle: got.response.userHandle ? toBase64Url(got.response.userHandle) : null,
    },
    extensions: {},
  }
}

/** Starts, asks for and finishes a passkey check: signing in with only a
 * passkey (`/auth/passkey/sign-in`), or the second step (`/auth/mfa/passkey`). */
export async function checkPasskey(path: '/auth/passkey/sign-in' | '/auth/mfa/passkey'): Promise<void> {
  const start = await api<Ceremony>('POST', `${path}/start`)
  const credential = await signWithPasskey(start)
  await api('POST', `${path}/finish`, { ceremony: start.ceremony, credential })
}

/** Adds a passkey to the account; the first second step brings recovery codes. */
export async function registerPasskey(name: string): Promise<string[] | null> {
  const start = await api<Ceremony>('POST', '/auth/passkeys/register/start')
  const credential = await createPasskey(start)
  const { recovery_codes } = await api<{ recovery_codes: string[] | null }>('POST', '/auth/passkeys/register/finish', {
    ceremony: start.ceremony,
    name,
    credential,
  })
  return recovery_codes
}

/** A name for a new passkey the user will recognize in the list later. */
export function deviceName(userAgent = navigator.userAgent): string {
  const os =
    /iPhone|iPad/.test(userAgent) ? 'iPhone or iPad'
    : /Android/.test(userAgent) ? 'Android'
    : /Windows/.test(userAgent) ? 'Windows PC'
    : /Mac OS X/.test(userAgent) ? 'Mac'
    : /Linux|CrOS/.test(userAgent) ? 'Linux PC'
    : 'This device'
  return os
}
