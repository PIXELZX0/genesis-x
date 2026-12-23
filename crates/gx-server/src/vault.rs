//! The vault: logins (username, password, one-time code, passkeys) and API keys that
//! people keep and give to agents, who use them without reading them.
//!
//! * Who sees what: a personal item only its owner (organization admins included); a
//!   team item the team; an organization item everyone in it. Only people who manage
//!   an item (its owner; for shared items admins, team maintainers and whoever made it)
//!   read its secrets, use its passkeys, change it or give it to agents.
//! * Passkeys: the vault is the authenticator. It keeps each P-256 private key sealed
//!   and signs for agents' browsers and for the iOS app's AutoFill; nothing else ever
//!   holds the key.
//! * One-time codes (TOTP, RFC 6238) are computed here from the sealed seed.
use crate::rbac::{Access, Res};
use crate::webauthn::{b64url, ES256};
use hmac::{Hmac, Mac};
use p256::ecdsa::{signature::Signer, DerSignature, SigningKey};
use rand::{seq::SliceRandom, Rng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub const KINDS: &[&str] = &["login", "api_key"];
pub const MAX_SITES: usize = 20;
pub const MAX_SECRET: usize = 10_000;

/// An item without its secrets.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Item {
    pub id: Uuid,
    pub org_id: Uuid,
    pub team_id: Option<Uuid>,
    pub owner_id: Option<Uuid>,
    pub kind: String,
    pub name: String,
    pub username: Option<String>,
    pub sites: Vec<String>,
    pub env_name: Option<String>,
    pub has_secret: bool,
    pub has_totp: bool,
    pub notes: String,
    pub created_by: Option<Uuid>,
    pub created_by_agent: Option<Uuid>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
    pub last_used_at: Option<chrono::DateTime<chrono::Utc>>,
}

pub const ITEM_COLS: &str = "i.id, i.org_id, i.team_id, i.owner_id, i.kind, i.name, i.username, i.sites, i.env_name, \
     i.secret_enc IS NOT NULL AS has_secret, i.totp_enc IS NOT NULL AS has_totp, i.notes, i.created_by, \
     i.created_by_agent, i.created_at, i.updated_at, i.last_used_at";

impl Item {
    pub fn scope(&self) -> &'static str {
        match (self.owner_id, self.team_id) {
            (Some(_), _) => "personal",
            (None, Some(_)) => "team",
            (None, None) => "org",
        }
    }

    /// The environment variable a command gets an API key as.
    pub fn env(&self) -> String {
        self.env_name.clone().unwrap_or_else(|| env_name(&self.name))
    }
}

pub fn can_see(acc: &Access, it: &Item) -> bool {
    match it.owner_id {
        Some(owner) => owner == acc.user_id,
        None => acc.can_view(Res::Vault, it.team_id),
    }
}

pub fn can_manage(acc: &Access, it: &Item) -> bool {
    match it.owner_id {
        Some(owner) => owner == acc.user_id,
        None => acc.can_manage(Res::Vault, it.team_id, it.created_by),
    }
}

/// `GITHUB_TOKEN` from "GitHub token".
pub fn env_name(name: &str) -> String {
    let mut s: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' }).collect();
    while s.contains("__") {
        s = s.replace("__", "_");
    }
    let s = s.trim_matches('_').to_string();
    match s.chars().next() {
        None => "SECRET".into(),
        Some(c) if c.is_ascii_digit() => format!("_{s}"),
        _ => s,
    }
}

pub fn valid_env_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        && !s.starts_with(|c: char| c.is_ascii_digit())
}

/// The sites as host names, or why one is not a site.
pub fn normalize_sites(sites: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for s in sites.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let host = gx_proto::vm::normalize_site(s).ok_or_else(|| format!("{s:?} is not a website address"))?;
        if !out.contains(&host) {
            out.push(host);
        }
    }
    if out.len() > MAX_SITES {
        return Err(format!("at most {MAX_SITES} sites"));
    }
    Ok(out)
}

/// A random password: letters, digits and symbols, with at least one of each.
pub fn generate_password(len: usize) -> String {
    const LOWER: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
    const UPPER: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
    const DIGITS: &[u8] = b"23456789";
    const SYMBOLS: &[u8] = b"-_.!@#%+=";
    let len = len.clamp(12, 64);
    let mut rng = rand::thread_rng();
    let all: Vec<u8> = [LOWER, UPPER, DIGITS, SYMBOLS].concat();
    let mut out: Vec<u8> = [LOWER, UPPER, DIGITS, SYMBOLS].iter().map(|set| set[rng.gen_range(0..set.len())]).collect();
    while out.len() < len {
        out.push(all[rng.gen_range(0..all.len())]);
    }
    out.shuffle(&mut rng);
    String::from_utf8(out).expect("ascii")
}

// ---- One-time codes ----

/// How a site's one-time codes are made, as an otpauth:// URI or a setup key describes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Totp {
    /// The seed, base32 as sites show it, upper case without spaces.
    pub secret: String,
    pub digits: u32,
    pub period: u64,
    /// SHA1 (nearly every site), SHA256 or SHA512.
    pub algorithm: String,
}

fn base32_decode(s: &str) -> Option<Vec<u8>> {
    const ALPHABET: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut bits: u64 = 0;
    let mut n = 0;
    let mut out = Vec::new();
    for c in s.chars().filter(|c| !c.is_whitespace() && *c != '-' && *c != '=') {
        let v = ALPHABET.find(c.to_ascii_uppercase())? as u64;
        bits = (bits << 5) | v;
        n += 5;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
            bits &= (1 << n) - 1;
        }
    }
    (!out.is_empty()).then_some(out)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl Totp {
    /// From an `otpauth://totp/...?secret=...` URI or a bare setup key.
    pub fn parse(input: &str) -> Result<Self, String> {
        let input = input.trim();
        let mut t = Totp { secret: String::new(), digits: 6, period: 30, algorithm: "SHA1".into() };
        if let Some(rest) = input.strip_prefix("otpauth://") {
            let (kind, rest) = rest.split_once('/').ok_or("not an otpauth URI")?;
            if !kind.eq_ignore_ascii_case("totp") {
                return Err("only time-based one-time codes (totp) are supported".into());
            }
            let query = rest.split_once('?').map(|(_, q)| q).unwrap_or("");
            for pair in query.split('&') {
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                let v = percent_decode(v);
                match k.to_ascii_lowercase().as_str() {
                    "secret" => t.secret = v,
                    "digits" => t.digits = v.parse().map_err(|_| "digits must be a number")?,
                    "period" => t.period = v.parse().map_err(|_| "period must be a number")?,
                    "algorithm" => t.algorithm = v.to_ascii_uppercase(),
                    _ => {}
                }
            }
        } else {
            t.secret = input.to_string();
        }
        t.secret = t
            .secret
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-' && *c != '=')
            .collect::<String>()
            .to_ascii_uppercase();
        if base32_decode(&t.secret).is_none_or(|k| k.len() < 10) {
            return Err("the one-time code key is not a valid base32 setup key".into());
        }
        if !(6..=8).contains(&t.digits) {
            return Err("one-time codes have 6 to 8 digits".into());
        }
        if !(15..=120).contains(&t.period) {
            return Err("the one-time code period must be 15 to 120 seconds".into());
        }
        if !["SHA1", "SHA256", "SHA512"].contains(&t.algorithm.as_str()) {
            return Err("the one-time code algorithm must be SHA1, SHA256 or SHA512".into());
        }
        Ok(t)
    }

    /// The code for a moment (seconds since 1970).
    pub fn code_at(&self, unix: u64) -> String {
        let key = base32_decode(&self.secret).unwrap_or_default();
        let counter = (unix / self.period).to_be_bytes();
        let mac = match self.algorithm.as_str() {
            "SHA256" => hmac_bytes::<Hmac<Sha256>>(&key, &counter),
            "SHA512" => hmac_bytes::<Hmac<sha2::Sha512>>(&key, &counter),
            _ => hmac_bytes::<Hmac<sha1::Sha1>>(&key, &counter),
        };
        let off = (mac[mac.len() - 1] & 0x0f) as usize;
        let bin = u32::from_be_bytes([mac[off] & 0x7f, mac[off + 1], mac[off + 2], mac[off + 3]]);
        format!("{:0width$}", bin % 10u32.pow(self.digits), width = self.digits as usize)
    }

    /// The current code and how many seconds it stays valid.
    pub fn now(&self) -> (String, u64) {
        let unix = chrono::Utc::now().timestamp().max(0) as u64;
        (self.code_at(unix), self.period - unix % self.period)
    }
}

fn hmac_bytes<M: Mac + hmac::digest::KeyInit>(key: &[u8], msg: &[u8]) -> Vec<u8> {
    let mut m = <M as hmac::digest::KeyInit>::new_from_slice(key).expect("hmac takes any key");
    m.update(msg);
    m.finalize().into_bytes().to_vec()
}

// ---- Passkeys: the vault as authenticator ----

const FLAG_UP: u8 = 0x01;
const FLAG_UV: u8 = 0x04;
/// Backup eligible and backed up: the passkey is kept by a service, not one device.
const FLAG_BE: u8 = 0x08;
const FLAG_BS: u8 = 0x10;
const FLAG_AT: u8 = 0x40;
/// The vault's authenticator model (AAGUID), the same for every passkey it makes.
pub const AAGUID: [u8; 16] = *b"GenesisX-vault01";

pub fn new_key() -> SigningKey {
    SigningKey::random(&mut rand::rngs::OsRng)
}

pub fn key_from(bytes: &[u8]) -> Result<SigningKey, String> {
    SigningKey::from_slice(bytes).map_err(|_| "the passkey's stored key is unreadable".to_string())
}

pub fn new_credential_id() -> Vec<u8> {
    let mut id = vec![0u8; 32];
    rand::thread_rng().fill_bytes(&mut id);
    id
}

fn cbor(v: &ciborium::Value) -> Vec<u8> {
    let mut out = Vec::new();
    ciborium::ser::into_writer(v, &mut out).expect("cbor");
    out
}

/// The public key as a COSE_Key (what authenticator data carries).
pub fn cose_key(k: &SigningKey) -> Vec<u8> {
    use ciborium::Value;
    let p = k.verifying_key().to_encoded_point(false);
    cbor(&Value::Map(vec![
        (1.into(), 2.into()),
        (3.into(), ES256.into()),
        ((-1).into(), 1.into()),
        ((-2).into(), Value::Bytes(p.x().expect("x").to_vec())),
        ((-3).into(), Value::Bytes(p.y().expect("y").to_vec())),
    ]))
}

/// The public key as SubjectPublicKeyInfo DER (what `getPublicKey()` returns).
pub fn spki(k: &SigningKey) -> Vec<u8> {
    let mut out = hex::decode("3059301306072a8648ce3d020106082a8648ce3d030107034200").expect("hex");
    out.extend_from_slice(k.verifying_key().to_encoded_point(false).as_bytes());
    out
}

fn auth_data(rp_id: &str, cred: Option<(&[u8], &SigningKey)>) -> Vec<u8> {
    let mut b = Sha256::digest(rp_id.as_bytes()).to_vec();
    let flags = FLAG_UP | FLAG_UV | FLAG_BE | FLAG_BS | if cred.is_some() { FLAG_AT } else { 0 };
    b.push(flags);
    // Synced passkeys count nothing: the same key signs on many devices.
    b.extend(0u32.to_be_bytes());
    if let Some((id, key)) = cred {
        b.extend(AAGUID);
        b.extend((id.len() as u16).to_be_bytes());
        b.extend(id);
        b.extend(cose_key(key));
    }
    b
}

/// What `create()` returns for a new passkey: its authenticator data and the
/// attestation object around it (format "none").
pub struct Registration {
    pub auth_data: Vec<u8>,
    pub attestation_object: Vec<u8>,
}

pub fn register(rp_id: &str, credential_id: &[u8], key: &SigningKey) -> Registration {
    use ciborium::Value;
    let auth = auth_data(rp_id, Some((credential_id, key)));
    let att = cbor(&Value::Map(vec![
        ("fmt".into(), "none".into()),
        ("attStmt".into(), Value::Map(vec![])),
        ("authData".into(), Value::Bytes(auth.clone())),
    ]));
    Registration { auth_data: auth, attestation_object: att }
}

/// Signs a sign-in: authenticator data and the DER signature over it and the hash of
/// the client data.
pub fn assert(rp_id: &str, key: &SigningKey, client_data_hash: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let auth = auth_data(rp_id, None);
    let mut msg = auth.clone();
    msg.extend_from_slice(client_data_hash);
    let sig: DerSignature = key.sign(&msg);
    (auth, sig.as_bytes().to_vec())
}

/// The page origin (`https://host[:port]`) of a URL.
pub fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let auth = rest.split(['/', '?', '#']).next()?;
    let auth = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
    (!auth.is_empty()).then(|| format!("{}://{}", scheme.to_ascii_lowercase(), auth.to_ascii_lowercase()))
}

/// Whether a page on `url` may use passkeys for `rp_id`, as a browser decides: a secure
/// page (https, or http on this machine) whose host is the relying party ID or under it.
pub fn rp_allowed(url: &str, rp_id: &str) -> Result<(), String> {
    let host = gx_proto::vm::url_host(url).ok_or("the browser is not on a website")?;
    let local = host == "localhost" || host.ends_with(".localhost") || host == "127.0.0.1" || host == "::1";
    if !url.starts_with("https://") && !(url.starts_with("http://") && local) {
        return Err(format!("passkeys work only on secure (https) pages; the page is {url}"));
    }
    let rp = rp_id.trim().to_ascii_lowercase();
    if rp.is_empty() || (!rp.contains('.') && rp != "localhost") {
        return Err(format!("{rp_id:?} is not a relying party a page may name"));
    }
    if !gx_proto::vm::site_matches(&host, &rp) {
        return Err(format!("a page on {host} may not use passkeys of {rp}"));
    }
    Ok(())
}

/// The client data a browser would make for a ceremony on `origin`, in a frame of a
/// page on `top_origin` when that is another origin.
pub fn client_data(ty: &str, challenge_b64: &str, origin: &str, top_origin: Option<&str>) -> Vec<u8> {
    let mut cd = serde_json::json!({ "type": ty, "challenge": challenge_b64, "origin": origin, "crossOrigin": false });
    if let Some(top) = top_origin {
        cd["crossOrigin"] = true.into();
        cd["topOrigin"] = top.into();
    }
    serde_json::to_vec(&cd).expect("json")
}

pub fn b64(b: &[u8]) -> String {
    b64url(b)
}

// ---- Storage shared by the API and the agents' credentials tool ----

pub async fn fetch(db: &sqlx::PgPool, id: Uuid) -> sqlx::Result<Option<Item>> {
    sqlx::query_as(&format!("SELECT {ITEM_COLS} FROM vault_items i WHERE i.id = $1")).bind(id).fetch_optional(db).await
}

/// `base`, or `base (2)`, `base (3)`, … when an item in the same place has that name.
pub async fn free_name(db: &sqlx::PgPool, org: Uuid, owner: Option<Uuid>, base: &str) -> sqlx::Result<String> {
    let taken: Vec<String> = sqlx::query_scalar(
        "SELECT lower(name) FROM vault_items WHERE org_id = $1 AND owner_id IS NOT DISTINCT FROM $2",
    )
    .bind(org)
    .bind(owner)
    .fetch_all(db)
    .await?;
    let base: String = base.chars().take(90).collect();
    let mut name = base.clone();
    let mut n = 2;
    while taken.contains(&name.to_lowercase()) {
        name = format!("{base} ({n})");
        n += 1;
    }
    Ok(name)
}

/// A passkey as listed: never its key.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Passkey {
    pub id: Uuid,
    pub item_id: Uuid,
    pub rp_id: String,
    pub credential_id: Vec<u8>,
    pub user_handle: Vec<u8>,
    pub user_name: String,
    pub display_name: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub last_used_at: Option<chrono::DateTime<chrono::Utc>>,
}

pub const PASSKEY_COLS: &str =
    "id, item_id, rp_id, credential_id, user_handle, user_name, display_name, created_at, last_used_at";

impl Passkey {
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id, "rp_id": self.rp_id, "credential_id": b64(&self.credential_id),
            "user_handle": b64(&self.user_handle), "user_name": self.user_name, "display_name": self.display_name,
            "created_at": self.created_at, "last_used_at": self.last_used_at,
        })
    }
}

pub async fn passkeys_of(db: &sqlx::PgPool, items: &[Uuid]) -> sqlx::Result<Vec<Passkey>> {
    sqlx::query_as(&format!("SELECT {PASSKEY_COLS} FROM vault_passkeys WHERE item_id = ANY($1) ORDER BY created_at"))
        .bind(items)
        .fetch_all(db)
        .await
}

/// Makes a passkey for a login and keeps its key sealed. The relying party joins the
/// login's sites, so the login fills on that site too.
pub async fn add_passkey(
    st: &crate::state::AppState,
    item: Uuid,
    rp_id: &str,
    user_handle: &[u8],
    user_name: &str,
    display_name: &str,
) -> sqlx::Result<(Passkey, Registration)> {
    let key = new_key();
    let cred = new_credential_id();
    let reg = register(rp_id, &cred, &key);
    let id = Uuid::new_v4();
    // An authenticator keeps one passkey per account of a site: a new one replaces it.
    sqlx::query("DELETE FROM vault_passkeys WHERE item_id = $1 AND rp_id = $2 AND user_handle = $3")
        .bind(item)
        .bind(rp_id)
        .bind(user_handle)
        .execute(&st.db)
        .await?;
    let p: Passkey = sqlx::query_as(&format!(
        "INSERT INTO vault_passkeys (id, item_id, rp_id, credential_id, user_handle, user_name, display_name, key_enc)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8) RETURNING {PASSKEY_COLS}"
    ))
    .bind(id)
    .bind(item)
    .bind(rp_id)
    .bind(&cred)
    .bind(user_handle)
    .bind(user_name)
    .bind(display_name)
    .bind(st.crypto.seal(&key.to_bytes()))
    .fetch_one(&st.db)
    .await?;
    sqlx::query(
        "UPDATE vault_items SET sites = CASE WHEN $2 = ANY(sites) THEN sites ELSE array_append(sites, $2) END,
             username = COALESCE(NULLIF(username, ''), NULLIF($3, '')), updated_at = now() WHERE id = $1",
    )
    .bind(item)
    .bind(rp_id)
    .bind(user_name)
    .execute(&st.db)
    .await?;
    Ok((p, reg))
}

/// Signs a sign-in with a stored passkey and notes that it was used.
pub async fn sign(
    st: &crate::state::AppState,
    passkey: Uuid,
    client_data_hash: &[u8],
) -> Result<(Passkey, Vec<u8>, Vec<u8>), String> {
    let row: Option<(Vec<u8>, String)> = sqlx::query_as("SELECT key_enc, rp_id FROM vault_passkeys WHERE id = $1")
        .bind(passkey)
        .fetch_optional(&st.db)
        .await
        .map_err(|e| e.to_string())?;
    let (key_enc, rp_id) = row.ok_or("the passkey was deleted")?;
    let key = key_from(&st.crypto.open(&key_enc).map_err(|e| e.to_string())?)?;
    let (auth, sig) = assert(&rp_id, &key, client_data_hash);
    let p: Passkey = sqlx::query_as(&format!(
        "UPDATE vault_passkeys SET last_used_at = now() WHERE id = $1 RETURNING {PASSKEY_COLS}"
    ))
    .bind(passkey)
    .fetch_one(&st.db)
    .await
    .map_err(|e| e.to_string())?;
    let _ =
        sqlx::query("UPDATE vault_items SET last_used_at = now() WHERE id = $1").bind(p.item_id).execute(&st.db).await;
    Ok((p, auth, sig))
}

/// The public key of a stored passkey as SubjectPublicKeyInfo, for `getPublicKey()`.
pub async fn public_spki(st: &crate::state::AppState, passkey: Uuid) -> Result<Vec<u8>, String> {
    let enc: Vec<u8> = sqlx::query_scalar("SELECT key_enc FROM vault_passkeys WHERE id = $1")
        .bind(passkey)
        .fetch_one(&st.db)
        .await
        .map_err(|e| e.to_string())?;
    Ok(spki(&key_from(&st.crypto.open(&enc).map_err(|e| e.to_string())?)?))
}

// ---- Opening the vault ----

/// How long the vault stays open without being used. Each use starts the time again.
pub const UNLOCK_MINUTES: i32 = 15;

/// Fails with 423 unless this sign-in opened the vault with a password or passkey in the
/// last `UNLOCK_MINUTES`; when it did, the time starts again.
pub async fn require_unlocked(st: &crate::state::AppState, actor: &crate::auth::Actor) -> crate::error::ApiResult<()> {
    let open: Option<(i32,)> = sqlx::query_as(
        "UPDATE vault_unlocks SET expires_at = now() + make_interval(mins => $3)
         WHERE credential = $1 AND user_id = $2 AND expires_at > now() RETURNING 1",
    )
    .bind(&actor.credential)
    .bind(actor.user_id)
    .bind(UNLOCK_MINUTES)
    .fetch_optional(&st.db)
    .await?;
    match open {
        Some(_) => Ok(()),
        None => Err(crate::error::AppError::VaultLocked(
            "the vault is locked: confirm it is you with your password or a passkey".into(),
        )),
    }
}

/// Opens the vault for this sign-in; returns when it locks if left alone.
pub async fn unlock(
    st: &crate::state::AppState,
    actor: &crate::auth::Actor,
    how: &str,
) -> crate::error::ApiResult<chrono::DateTime<chrono::Utc>> {
    sqlx::query("DELETE FROM vault_unlocks WHERE expires_at < now()").execute(&st.db).await?;
    let (until,): (chrono::DateTime<chrono::Utc>,) = sqlx::query_as(
        "INSERT INTO vault_unlocks (credential, user_id, expires_at) VALUES ($1, $2, now() + make_interval(mins => $3))
         ON CONFLICT (credential) DO UPDATE SET user_id = EXCLUDED.user_id, expires_at = EXCLUDED.expires_at
         RETURNING expires_at",
    )
    .bind(&actor.credential)
    .bind(actor.user_id)
    .bind(UNLOCK_MINUTES)
    .fetch_one(&st.db)
    .await?;
    crate::audit::record(&st.db, None, crate::audit::By::User(actor), "vault.unlock", how).await;
    Ok(until)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::webauthn::{self, ClientData, Expect};

    #[test]
    fn totp_matches_rfc6238() {
        // RFC 6238 appendix B: the ASCII key "12345678901234567890", 8 digits.
        let t =
            Totp { secret: "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ".into(), digits: 8, period: 30, algorithm: "SHA1".into() };
        assert_eq!(t.code_at(59), "94287082");
        assert_eq!(t.code_at(1111111109), "07081804");
        assert_eq!(t.code_at(20000000000), "65353130");
        let sha256 = Totp {
            secret: "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZA".into(),
            algorithm: "SHA256".into(),
            ..t.clone()
        };
        assert_eq!(sha256.code_at(59), "46119246");
    }

    #[test]
    fn totp_parses_uris_and_keys() {
        let t = Totp::parse("otpauth://totp/GitHub:me?secret=jbsw%20y3dp-ehpk3pxp&issuer=GitHub&digits=6").unwrap();
        assert_eq!(t.secret, "JBSWY3DPEHPK3PXP");
        assert_eq!((t.digits, t.period, t.algorithm.as_str()), (6, 30, "SHA1"));
        assert_eq!(Totp::parse("jbsw y3dp ehpk 3pxp").unwrap().secret, "JBSWY3DPEHPK3PXP");
        assert!(Totp::parse("otpauth://hotp/x?secret=JBSWY3DPEHPK3PXP").is_err());
        assert!(Totp::parse("not base32!").is_err());
        assert_eq!(Totp::parse("JBSWY3DPEHPK3PXP").unwrap().code_at(0).len(), 6);
    }

    #[test]
    fn passwords_and_env_names() {
        let p = generate_password(20);
        assert_eq!(p.len(), 20);
        assert!(p.chars().any(|c| c.is_ascii_digit()) && p.chars().any(|c| c.is_ascii_uppercase()));
        assert_ne!(generate_password(20), p);
        assert_eq!(generate_password(4).len(), 12);
        assert_eq!(env_name("GitHub token"), "GITHUB_TOKEN");
        assert_eq!(env_name("  openai / prod "), "OPENAI_PROD");
        assert_eq!(env_name("1password"), "_1PASSWORD");
        assert!(valid_env_name("OPENAI_API_KEY") && !valid_env_name("lower") && !valid_env_name("1X"));
        assert_eq!(
            normalize_sites(&["https://GitHub.com/login".into(), "github.com".into()]).unwrap(),
            vec!["github.com"]
        );
        assert!(normalize_sites(&["not a site".into()]).is_err());
    }

    /// What the vault signs passes the same checks the panel makes on real passkeys.
    #[test]
    fn passkeys_verify_like_real_ones() {
        let key = new_key();
        let id = new_credential_id();
        let reg = register("example.com", &id, &key);
        let origin = "https://login.example.com";
        let challenge = b"register-challenge";
        let cd_json = client_data("webauthn.create", &b64(challenge), origin, None);
        let cd = ClientData::parse(&cd_json).unwrap();
        let exp = Expect { origin, rp_id: "example.com" };
        let cred = webauthn::verify_registration(&exp, &cd, &reg.attestation_object, &id).unwrap();

        let cd_json = client_data("webauthn.get", &b64(b"sign-in"), origin, None);
        let cd = ClientData::parse(&cd_json).unwrap();
        let (auth, sig) = assert("example.com", &key, &Sha256::digest(&cd_json));
        webauthn::verify_assertion(&exp, &cd, &cd_json, &auth, &sig, &cred.public_key, 0).unwrap();
        // Another site's relying party ID fails.
        let (auth, sig) = assert("evil.com", &key, &Sha256::digest(&cd_json));
        assert!(webauthn::verify_assertion(&exp, &cd, &cd_json, &auth, &sig, &cred.public_key, 0).is_err());
        assert_eq!(spki(&key).len(), 91);
    }

    #[test]
    fn frames_on_other_sites_sign_as_cross_origin() {
        let cd: serde_json::Value =
            serde_json::from_slice(&client_data("webauthn.get", "Y2g", "https://example.com", None)).unwrap();
        assert_eq!(cd["crossOrigin"], false);
        assert!(cd.get("topOrigin").is_none());
        let cd = client_data("webauthn.get", "Y2g", "https://auth.example.com", Some("https://shop.example"));
        let cd: serde_json::Value = serde_json::from_slice(&cd).unwrap();
        assert_eq!(
            (cd["origin"].as_str(), cd["crossOrigin"].as_bool()),
            (Some("https://auth.example.com"), Some(true))
        );
        assert_eq!(cd["topOrigin"], "https://shop.example");
    }

    #[test]
    fn which_pages_may_use_passkeys() {
        assert!(rp_allowed("https://accounts.example.com/x", "example.com").is_ok());
        assert!(rp_allowed("https://example.com", "example.com").is_ok());
        assert!(rp_allowed("http://localhost:8000/", "localhost").is_ok());
        assert!(rp_allowed("http://example.com/", "example.com").is_err());
        assert!(rp_allowed("https://evil.com/", "example.com").is_err());
        assert!(rp_allowed("https://example.com/", "com").is_err());
        assert!(rp_allowed("https://notexample.com/", "example.com").is_err());
        assert_eq!(origin_of("https://u@Ex.com:8443/a?b").as_deref(), Some("https://ex.com:8443"));
    }
}
