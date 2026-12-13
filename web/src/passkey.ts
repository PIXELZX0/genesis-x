// Passkeys (WebAuthn) in the browser: the server sends options with base64url where
// WebAuthn wants bytes, and gets the credential back the same way.
import { post } from './api'
import { t } from './i18n'

export interface Passkey {
  id: string
  name: string
  rp_id: string
  backed_up: boolean
  created_at: string
  last_used_at: string | null
}

/**
 * Why passkeys cannot work here, or null when they can. WebAuthn exists only in secure
 * contexts (HTTPS or localhost), and passkeys are scoped to a domain name, never an IP.
 */
export function passkeyBlocker(): string | null {
  if (!window.isSecureContext || !window.PublicKeyCredential) {
    return window.isSecureContext ? t('passkey.noBrowser') : t('passkey.needHttps')
  }
  const h = location.hostname
  if (/^\d+\.\d+\.\d+\.\d+$/.test(h) || h.includes(':') || h.startsWith('[')) return t('passkey.needDomain')
  return null
}

function bytes(s: string): ArrayBuffer {
  const b = atob(s.replace(/-/g, '+').replace(/_/g, '/'))
  const out = new Uint8Array(b.length)
  for (let i = 0; i < b.length; i++) out[i] = b.charCodeAt(i)
  return out.buffer
}

function b64url(buf: ArrayBuffer | null): string {
  if (!buf) return ''
  let s = ''
  for (const c of new Uint8Array(buf)) s += String.fromCharCode(c)
  return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')
}

type Json = Record<string, any>
type Descriptor = { type: 'public-key'; id: string; transports?: AuthenticatorTransport[] }

/** Turns a WebAuthn error into something to show, or null when the user just cancelled. */
export function passkeyError(e: unknown): unknown {
  if (e instanceof DOMException) {
    if (e.name === 'NotAllowedError' || e.name === 'AbortError') return null
    if (e.name === 'InvalidStateError') return new Error(t('passkey.alreadyHere'))
    if (e.name === 'SecurityError') return new Error(t('passkey.needDomain'))
  }
  return e
}

/** Makes a passkey on this device and registers it with the signed-in account. */
export async function addPasskey(name: string): Promise<Passkey> {
  const { publicKey: o } = await post<{ publicKey: Json }>('/api/auth/passkeys/register/begin')
  const cred = (await navigator.credentials.create({
    publicKey: {
      ...o,
      challenge: bytes(o.challenge),
      user: { ...o.user, id: bytes(o.user.id) },
      excludeCredentials: (o.excludeCredentials as Descriptor[]).map((c) => ({ ...c, id: bytes(c.id) })),
    } as PublicKeyCredentialCreationOptions,
  })) as PublicKeyCredential | null
  if (!cred) throw new DOMException('cancelled', 'NotAllowedError')
  const r = cred.response as AuthenticatorAttestationResponse
  return post<Passkey>('/api/auth/passkeys/register/finish', {
    name,
    credential: {
      id: cred.id,
      rawId: b64url(cred.rawId),
      type: cred.type,
      response: {
        clientDataJSON: b64url(r.clientDataJSON),
        attestationObject: b64url(r.attestationObject),
        transports: r.getTransports?.() ?? [],
      },
    },
  })
}

/**
 * Asks the browser to sign the challenge from `beginPath` with a passkey for this site,
 * and returns the signature as the server reads it. `conditional` offers the passkeys in
 * the email field's autofill instead of opening a dialog, and waits until one is picked.
 */
export async function passkeyAssertion(beginPath: string, opts: { conditional?: boolean; signal?: AbortSignal } = {}) {
  const { publicKey: o } = await post<{ publicKey: Json }>(beginPath)
  const cred = (await navigator.credentials.get({
    mediation: opts.conditional ? 'conditional' : 'optional',
    signal: opts.signal,
    publicKey: {
      ...o,
      challenge: bytes(o.challenge),
      allowCredentials: ((o.allowCredentials ?? []) as Descriptor[]).map((c) => ({ ...c, id: bytes(c.id) })),
    } as PublicKeyCredentialRequestOptions,
  })) as PublicKeyCredential | null
  if (!cred) throw new DOMException('cancelled', 'NotAllowedError')
  const r = cred.response as AuthenticatorAssertionResponse
  return {
    id: cred.id,
    rawId: b64url(cred.rawId),
    type: cred.type,
    response: {
      clientDataJSON: b64url(r.clientDataJSON),
      authenticatorData: b64url(r.authenticatorData),
      signature: b64url(r.signature),
      userHandle: b64url(r.userHandle),
    },
  }
}

/** Signs in with a passkey the browser holds for this site. */
export async function signInWithPasskey(opts: { conditional?: boolean; signal?: AbortSignal } = {}) {
  const credential = await passkeyAssertion('/api/auth/passkey/login/begin', opts)
  await post('/api/auth/passkey/login/finish', { credential })
}

/** Opens the vault with one of the signed-in person's passkeys. */
export async function unlockVaultWithPasskey() {
  const credential = await passkeyAssertion('/api/vault/unlock/passkey/begin')
  return post<VaultLockState>('/api/vault/unlock/passkey/finish', { credential })
}

export interface VaultLockState {
  unlocked: boolean
  expires_at: string | null
  minutes: number
  passkeys?: boolean
}

/** Whether the browser can offer passkeys in autofill (conditional mediation). */
export async function canAutofillPasskeys(): Promise<boolean> {
  if (passkeyBlocker()) return false
  try {
    return (await PublicKeyCredential.isConditionalMediationAvailable?.()) ?? false
  } catch {
    return false
  }
}

/** A default name for a new passkey: the browser and system it was made on. */
export function suggestName(): string {
  const ua = navigator.userAgent
  const os = /iPhone|iPad/.test(ua) ? 'iOS' : /Android/.test(ua) ? 'Android' : /Mac OS X/.test(ua) ? 'macOS' : /Windows/.test(ua) ? 'Windows' : /CrOS/.test(ua) ? 'ChromeOS' : /Linux/.test(ua) ? 'Linux' : ''
  const browser = /Edg\//.test(ua) ? 'Edge' : /Firefox\//.test(ua) ? 'Firefox' : /Chrome\//.test(ua) ? 'Chrome' : /Safari\//.test(ua) ? 'Safari' : ''
  return [os, browser].filter(Boolean).join(' · ') || 'Passkey'
}
