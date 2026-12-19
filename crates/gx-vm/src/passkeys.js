// Runs in every page and frame before their own scripts (a preload script; Chromium runs
// it in the page only, passing topOnly). It stands in
// for the browser's passkey authenticator: navigator.credentials.create() and .get()
// with publicKey options wait here until the control plane answers through
// window[Symbol.for('gx.passkeys')]. The vault keeps the private keys; this page never
// sees them. The origin the vault signs for comes from the browser, not from this
// script, so a page that tampers with it only gets signatures for its own site.
// hide (from stealth.js) makes the replaced methods print as native code; they sit
// where the browser's own do (CredentialsContainer.prototype), with the same length.
(topOnly, hide = (fn) => fn) => {
  const KEY = Symbol.for('gx.passkeys');
  if ((topOnly && window.top !== window) || window[KEY]) return;
  const creds = navigator.credentials;
  if (!creds || typeof PublicKeyCredential === 'undefined') return;

  const enc = (v) => {
    if (v == null) return null;
    const u =
      v instanceof ArrayBuffer
        ? new Uint8Array(v)
        : ArrayBuffer.isView(v)
          ? new Uint8Array(v.buffer, v.byteOffset, v.byteLength)
          : null;
    if (!u) return null;
    let s = '';
    for (let i = 0; i < u.length; i++) s += String.fromCharCode(u[i]);
    return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  };
  const dec = (s) => {
    s = String(s).replace(/-/g, '+').replace(/_/g, '/');
    while (s.length % 4) s += '=';
    const b = atob(s);
    const u = new Uint8Array(b.length);
    for (let i = 0; i < b.length; i++) u[i] = b.charCodeAt(i);
    return u.buffer;
  };
  const def = (o, k, v) => Object.defineProperty(o, k, { value: v, enumerable: true, configurable: true });
  const proto = (name) => (window[name] && window[name].prototype) || Object.prototype;
  const transports = ['hybrid', 'internal'];

  function credential(kind, r) {
    const resp = Object.create(proto(kind === 'get' ? 'AuthenticatorAssertionResponse' : 'AuthenticatorAttestationResponse'));
    def(resp, 'clientDataJSON', dec(r.clientDataJSON));
    if (kind === 'get') {
      def(resp, 'authenticatorData', dec(r.authenticatorData));
      def(resp, 'signature', dec(r.signature));
      def(resp, 'userHandle', r.userHandle ? dec(r.userHandle) : null);
    } else {
      def(resp, 'attestationObject', dec(r.attestationObject));
      def(resp, 'getTransports', () => transports.slice());
      def(resp, 'getAuthenticatorData', () => dec(r.authenticatorData));
      def(resp, 'getPublicKey', () => dec(r.publicKey));
      def(resp, 'getPublicKeyAlgorithm', () => -7);
    }
    const ext = kind === 'create' ? { credProps: { rk: true } } : {};
    const c = Object.create(proto('PublicKeyCredential'));
    def(c, 'id', r.id);
    def(c, 'rawId', dec(r.id));
    def(c, 'type', 'public-key');
    def(c, 'authenticatorAttachment', 'platform');
    def(c, 'response', resp);
    def(c, 'getClientExtensionResults', () => ext);
    def(c, 'toJSON', () => {
      const response = { clientDataJSON: r.clientDataJSON };
      if (kind === 'get') {
        Object.assign(response, { authenticatorData: r.authenticatorData, signature: r.signature, userHandle: r.userHandle || null });
      } else {
        Object.assign(response, {
          attestationObject: r.attestationObject,
          authenticatorData: r.authenticatorData,
          publicKey: r.publicKey,
          publicKeyAlgorithm: -7,
          transports: transports.slice(),
        });
      }
      return { id: r.id, rawId: r.id, type: 'public-key', authenticatorAttachment: 'platform', clientExtensionResults: ext, response };
    });
    return c;
  }

  // What the page asks for, as JSON the control plane reads.
  function describe(kind, o) {
    const pk = o.publicKey;
    const sel = pk.authenticatorSelection || {};
    const req = {
      kind,
      mediation: o.mediation || null,
      challenge: enc(pk.challenge),
      userVerification: (kind === 'get' ? pk.userVerification : sel.userVerification) || 'preferred',
      timeout: pk.timeout || null,
    };
    if (!req.challenge) throw new TypeError('publicKey.challenge is required');
    if (kind === 'get') {
      return Object.assign(req, { rpId: pk.rpId || location.hostname, allow: (pk.allowCredentials || []).map((c) => enc(c.id)) });
    }
    const user = pk.user || {};
    return Object.assign(req, {
      rpId: (pk.rp && pk.rp.id) || location.hostname,
      rpName: (pk.rp && pk.rp.name) || '',
      user: { id: enc(user.id), name: user.name || '', displayName: user.displayName || '' },
      algs: (pk.pubKeyCredParams || []).map((p) => p.alg),
      exclude: (pk.excludeCredentials || []).map((c) => enc(c.id)),
      residentKey: sel.residentKey || null,
    });
  }

  let pending = null;
  function ask(kind, o) {
    return new Promise((resolve, reject) => {
      const signal = o.signal;
      const aborted = () => (signal && signal.reason) || new DOMException('The operation was aborted.', 'AbortError');
      if (signal && signal.aborted) return reject(aborted());
      let req;
      try {
        req = describe(kind, o);
      } catch (e) {
        return reject(e);
      }
      // A newer request replaces one still waiting, as a browser's dialog would.
      if (pending) pending.fail('AbortError', 'A newer request replaced this one.');
      const p = { req, timer: 0 };
      const done = () => {
        if (pending === p) pending = null;
        clearTimeout(p.timer);
        if (signal) signal.removeEventListener('abort', onAbort);
      };
      const onAbort = () => {
        done();
        reject(aborted());
      };
      p.finish = (r) => {
        done();
        resolve(credential(kind, r));
      };
      p.fail = (name, msg) => {
        done();
        reject(new DOMException(msg || 'The operation either timed out or was not allowed.', name || 'NotAllowedError'));
      };
      if (signal) signal.addEventListener('abort', onAbort);
      if (o.mediation !== 'conditional') {
        const ms = Math.min(Math.max(Number(o.publicKey.timeout) || 300000, 60000), 600000);
        p.timer = setTimeout(() => p.fail('NotAllowedError'), ms);
      }
      pending = p;
    });
  }

  const box = Object.getPrototypeOf(creds);
  const origGet = box.get;
  const origCreate = box.create;
  const replace = (o, name, fn) => {
    const d = Object.getOwnPropertyDescriptor(o, name) || { configurable: true, writable: true };
    Object.defineProperty(o, name, { ...d, value: hide(fn, name) });
  };
  // Methods without parameters, as the browser's (length 0): the options are arguments[0].
  const methods = {
    get() {
      const o = arguments[0];
      return o && o.publicKey ? ask('get', o) : Reflect.apply(origGet, this, arguments);
    },
    create() {
      const o = arguments[0];
      return o && o.publicKey ? ask('create', o) : Reflect.apply(origCreate, this, arguments);
    },
  };
  replace(box, 'get', methods.get);
  replace(box, 'create', methods.create);
  // Methods, so each has its own source text (stealth.js tells them apart by it).
  const statics = {
    isUserVerifyingPlatformAuthenticatorAvailable() {
      return Promise.resolve(true);
    },
    isConditionalMediationAvailable() {
      return Promise.resolve(true);
    },
    getClientCapabilities() {
      return Promise.resolve({
        conditionalGet: true,
        conditionalCreate: false,
        hybridTransport: false,
        passkeyPlatformAuthenticator: true,
        userVerifyingPlatformAuthenticator: true,
        relatedOrigins: false,
      });
    },
  };
  for (const [k, v] of Object.entries(statics)) {
    try {
      replace(PublicKeyCredential, k, v);
    } catch (e) {}
  }
  Object.defineProperty(window, KEY, {
    value: Object.freeze({
      pending: () => (pending ? JSON.stringify(pending.req) : null),
      respond: (r) => (pending ? (pending.finish(r), 'ok') : 'none'),
      fail: (name, msg) => (pending ? (pending.fail(name, msg), 'ok') : 'none'),
    }),
  });
}
