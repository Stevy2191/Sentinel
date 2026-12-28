import { useMemo } from 'react'
import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'

interface Named {
  id: number
  name: string
}

export interface LastUse {
  at: string
  host: Named | null
  error: string | null
}

export interface Credential {
  id: number
  name: string
  kind: string
  user: string | null
  auth: string | null
  privacy: string | null
  encrypted: boolean
  /** Of a private key, to put on devices. */
  public_key?: string | null
  /** Which secrets are saved. They are never sent. */
  secrets_set: string[]
  folders: Named[]
  host_groups: Named[]
  /** Where a setting chooses it, in words. */
  used_by: string[]
  hosts: number
  last_worked: LastUse | null
  last_failed: LastUse | null
}

/** One to choose in the setting `snmp.credentials`. */
export interface CredentialChoice extends Named {
  kind: string
  allowed: 'yes' | 'some' | 'no'
}

/** What a try on a device came to. */
export interface TestReply {
  ok: boolean
  message: string
  address: string
  time_ms: number | null
  name: string | null
  description: string | null
}

export const KINDS = [
  { value: 'snmp_v3', label: 'SNMPv3' },
  { value: 'snmp_v2c', label: 'SNMPv2c' },
  { value: 'snmp_v1', label: 'SNMPv1' },
  { value: 'ssh', label: 'SSH' },
]
export const AUTH = [
  { value: 'sha1', label: 'SHA-1' },
  { value: 'sha224', label: 'SHA-224' },
  { value: 'sha256', label: 'SHA-256' },
  { value: 'sha384', label: 'SHA-384' },
  { value: 'sha512', label: 'SHA-512' },
]
export const PRIVACY = [
  { value: 'aes128', label: 'AES-128' },
  { value: 'aes192', label: 'AES-192' },
  { value: 'aes256', label: 'AES-256' },
  { value: 'aes192c', label: 'AES-192 (Cisco)' },
  { value: 'aes256c', label: 'AES-256 (Cisco)' },
  { value: 'none', label: 'None (not encrypted)' },
]

/** The most a host tries (MAX_CREDENTIALS in folders/resolve.rs). */
export const MOST_TRIED = 5

const labelOf = (all: Array<{ value: string; label: string }>, value: string | null) => all.find((x) => x.value === value)?.label ?? value ?? ''
export const kindLabel = (kind: string) => labelOf(KINDS, kind)

export function detailsText(c: Pick<Credential, 'kind' | 'user' | 'auth' | 'privacy'>): string {
  if (c.kind === 'ssh') return `User ${c.user}`
  if (c.kind !== 'snmp_v3') return 'Community ••••••'
  return `User ${c.user} · ${labelOf(AUTH, c.auth)} / ${c.privacy === 'none' ? 'not encrypted' : labelOf(PRIVACY, c.privacy)}`
}

export function usedByText(c: Pick<Credential, 'used_by' | 'hosts'>): string {
  if (c.used_by.length === 0) return 'Not used yet'
  const where = c.used_by.join(', ')
  return `${where.charAt(0).toUpperCase()}${where.slice(1)} · ${c.hosts === 1 ? '1 host' : `${c.hosts.toLocaleString('en-US')} hosts`}`
}

/** The last use, when that failed. */
export const failing = (c: Pick<Credential, 'last_worked' | 'last_failed'>) =>
  c.last_failed && (!c.last_worked || Date.parse(c.last_failed.at) > Date.parse(c.last_worked.at)) ? c.last_failed : null

export type Secret = 'community' | 'auth_password' | 'privacy_password' | 'password' | 'private_key' | 'enable_password'

/** A credential in the form. A secret left empty stays as it is. */
export interface CredentialDraft {
  name: string
  kind: string
  user: string
  auth: string
  privacy: string
  /** How it signs in over SSH. */
  by: 'password' | 'key'
  /** The device asks for a second password before it shows its configuration. */
  enable: boolean
  secrets: Record<Secret, string>
  folders: number[]
  host_groups: number[]
}

/** The folder with every host in it. */
const EVERYWHERE = 1

export function credentialDraft(c?: Credential): CredentialDraft {
  return {
    name: c?.name ?? '',
    kind: c?.kind ?? 'snmp_v3',
    user: c?.user ?? '',
    auth: c?.auth ?? 'sha256',
    privacy: c?.privacy ?? 'aes128',
    by: c?.secrets_set.includes('private_key') ? 'key' : 'password',
    enable: c?.secrets_set.includes('enable_password') ?? false,
    secrets: { community: '', auth_password: '', privacy_password: '', password: '', private_key: '', enable_password: '' },
    folders: c ? c.folders.map((f) => f.id) : [EVERYWHERE],
    host_groups: c?.host_groups.map((g) => g.id) ?? [],
  }
}

/** The secrets a draft needs. */
export function secretsOf(d: Pick<CredentialDraft, 'kind' | 'privacy' | 'by' | 'enable'>): Secret[] {
  if (d.kind === 'ssh') return [d.by === 'key' ? 'private_key' : 'password', ...(d.enable ? (['enable_password'] as const) : [])]
  if (d.kind !== 'snmp_v3') return ['community']
  return d.privacy === 'none' ? ['auth_password'] : ['auth_password', 'privacy_password']
}

export function credentialInput(d: CredentialDraft) {
  return {
    name: d.name.trim(),
    kind: d.kind,
    ...(d.kind === 'snmp_v3' ? { user: d.user.trim(), auth: d.auth, privacy: d.privacy } : {}),
    ...(d.kind === 'ssh' ? { user: d.user.trim(), sign_in: d.by, enable: d.enable } : {}),
    ...Object.fromEntries(secretsOf(d).filter((s) => d.secrets[s] !== '').map((s) => [s, d.secrets[s]])),
    folders: d.folders,
    host_groups: d.host_groups,
  }
}

export const useCredentials = () => useQuery({ queryKey: ['credentials'], queryFn: ({ signal }) => api<Credential[]>('GET', '/credentials', undefined, signal) })

/** Where a credential is chosen for: a host, a folder, or neither in a rule. */
export interface ChosenFor {
  host?: number
  folder?: number
  /** SNMP, unless said. */
  ssh?: boolean
}

export function useCredentialChoices({ host, folder, ssh }: ChosenFor = {}, enabled = true) {
  const query = [...(host !== undefined ? [`host_id=${host}`] : folder !== undefined ? [`folder_id=${folder}`] : []), ...(ssh ? ['for=ssh'] : [])].reduce((all, one) => `${all}${all ? '&' : '?'}${one}`, '')
  return useQuery({ queryKey: ['credentials', 'choices', query], queryFn: ({ signal }) => api<CredentialChoice[]>('GET', `/credentials/choices${query}`, undefined, signal), enabled })
}

/** The names of credentials by id, for those who may choose them. */
export function useCredentialNames(): ReadonlyMap<number, string> | undefined {
  const may = can(useMe(), 'inventory.edit')
  const { data: snmp } = useCredentialChoices({}, may)
  const { data: ssh } = useCredentialChoices({ ssh: true }, may)
  return useMemo(() => snmp && ssh && new Map([...snmp, ...ssh].map((c) => [c.id, c.name])), [snmp, ssh])
}
