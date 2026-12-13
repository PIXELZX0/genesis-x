//! Object storage over the S3 API: AWS S3 and the services that speak it (Cloudflare R2,
//! MinIO, Backblaze B2, Wasabi, Ceph, …). Requests are signed with AWS Signature
//! Version 4, in headers or as presigned URLs, so no SDK is needed.
//!
//! A [`Bucket`] is one connection an organization set up (see `api::buckets`). Keys
//! given here are relative to its prefix: an agent working in `reports/` of a
//! connection with the prefix `team-a/` touches `team-a/reports/…`, and cannot leave it.
use anyhow::{anyhow, bail, Context, Result};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use reqwest::{Method, StatusCode, Url};
use sha2::{Digest, Sha256};
use std::{sync::LazyLock, time::Duration};

static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .user_agent("GenesisX-S3/1")
        .connect_timeout(Duration::from_secs(15))
        .build()
        .expect("http client")
});

/// Bytes per part of a multipart upload. S3 wants at least 5 MiB for every part but the
/// last, and at most 10,000 parts: 8 MiB parts take objects up to 78 GiB.
pub const PART: usize = 8 << 20;
/// The largest object a single PUT (and so a presigned upload) may carry.
pub const MAX_PUT: u64 = 5 << 30;
/// How long a request that moves no body may take.
const SHORT: Duration = Duration::from_secs(60);
const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

#[derive(Debug, Clone)]
pub struct Bucket {
    /// `https://s3.eu-west-1.amazonaws.com`, `https://<account>.r2.cloudflarestorage.com`,
    /// `http://minio.internal:9000`: a scheme and a host, no path.
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    /// Where this connection's keys live in the bucket: empty, or ending in `/`.
    pub prefix: String,
    /// `endpoint/bucket/key` instead of `bucket.endpoint/key` (MinIO and most
    /// self-hosted services need it).
    pub path_style: bool,
    pub access_key: String,
    pub secret: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    /// Relative to the connection's prefix.
    pub key: String,
    pub size: u64,
    pub modified: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Listing {
    pub objects: Vec<Object>,
    /// "Folders" one level down, relative to the prefix, ending in `/`.
    pub folders: Vec<String>,
    /// Pass back as `token` for the next page.
    pub next: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    pub size: u64,
    pub content_type: Option<String>,
    pub modified: Option<String>,
}

/// Checks a key an agent or person gave: what S3 takes, without the parts some
/// S3-compatible servers that store files on disk would read as a path.
pub fn check_key(key: &str) -> Result<(), String> {
    if key.is_empty() {
        return Err("the key is empty".into());
    }
    if key.len() > 900 {
        return Err("the key is too long".into());
    }
    if key.chars().any(char::is_control) {
        return Err("keys cannot contain control characters".into());
    }
    if key.starts_with('/') {
        return Err("keys do not start with '/'".into());
    }
    if key.split('/').any(|s| s == ".." || s == ".") {
        return Err("keys cannot contain '.' or '..' segments".into());
    }
    Ok(())
}

/// A connection's prefix as stored: no leading `/`, one trailing `/`, or empty.
pub fn normalize_prefix(p: &str) -> Result<String, String> {
    let p = p.trim().trim_matches('/');
    if p.is_empty() {
        return Ok(String::new());
    }
    check_key(p).map_err(|e| format!("prefix: {e}"))?;
    Ok(format!("{p}/"))
}

/// The endpoint as stored (`scheme://host[:port]`), or why it will not do.
pub fn normalize_endpoint(e: &str) -> Result<String, String> {
    let e = e.trim().trim_end_matches('/');
    let url = Url::parse(e).map_err(|_| "the endpoint must be a URL such as https://s3.us-east-1.amazonaws.com")?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("the endpoint must start with https:// (or http://)".into());
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err("the endpoint needs a host".into());
    }
    if !matches!(url.path(), "" | "/") || url.query().is_some() {
        return Err("give only the endpoint's address, without a path; the bucket goes in its own field".into());
    }
    Ok(e.to_string())
}

/// Bucket names S3 and its look-alikes take (3–63 of a-z, 0-9, '.', '-', '_').
pub fn check_bucket_name(b: &str) -> Result<(), String> {
    let ok = (3..=63).contains(&b.len())
        && b.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || ".-_".contains(c))
        && b.chars().next().is_some_and(|c| c.is_ascii_alphanumeric());
    if ok {
        Ok(())
    } else {
        Err("bucket names are 3–63 lowercase letters, digits, '.', '-' or '_'".into())
    }
}

/// Percent-encodes as SigV4 wants: unreserved characters stay, the rest is `%XX`.
fn enc(s: &str, slash: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) || (b == b'/' && !slash) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn hmac(key: &[u8], data: &str) -> Vec<u8> {
    let mut m = Hmac::<Sha256>::new_from_slice(key).expect("any key length");
    m.update(data.as_bytes());
    m.finalize().into_bytes().to_vec()
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

/// The canonical query string: keys and values encoded, sorted by key then value.
fn query_string(q: &[(String, String)]) -> String {
    let mut pairs: Vec<(String, String)> = q.iter().map(|(k, v)| (enc(k, true), enc(v, true))).collect();
    pairs.sort();
    pairs.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&")
}

/// A request ready to send: its URL and the headers to send with it.
struct Signed {
    url: String,
    headers: Vec<(String, String)>,
}

impl Bucket {
    /// The full key in the bucket for a key relative to the prefix.
    pub fn full_key(&self, key: &str) -> String {
        format!("{}{key}", self.prefix)
    }

    /// Scheme, host header and path for a key ("" for the bucket itself).
    fn target(&self, key: &str) -> Result<(String, String, String)> {
        let url = Url::parse(&self.endpoint).context("bad endpoint")?;
        let host = url.host_str().ok_or_else(|| anyhow!("the endpoint has no host"))?;
        let host = match url.port() {
            Some(p) => format!("{host}:{p}"),
            None => host.to_string(),
        };
        let key = enc(key, false);
        Ok(if self.path_style {
            (url.scheme().to_string(), host, format!("/{}/{key}", enc(&self.bucket, true)))
        } else {
            (url.scheme().to_string(), format!("{}.{host}", self.bucket), format!("/{key}"))
        })
    }

    fn scope(&self, now: DateTime<Utc>) -> String {
        format!("{}/{}/s3/aws4_request", now.format("%Y%m%d"), self.region)
    }

    fn signature(&self, now: DateTime<Utc>, canonical_request: &str) -> String {
        let to_sign = format!(
            "AWS4-HMAC-SHA256\n{}\n{}\n{}",
            now.format("%Y%m%dT%H%M%SZ"),
            self.scope(now),
            sha256_hex(canonical_request.as_bytes())
        );
        let k = hmac(format!("AWS4{}", self.secret).as_bytes(), &now.format("%Y%m%d").to_string());
        let k = hmac(&k, &self.region);
        let k = hmac(&k, "s3");
        let k = hmac(&k, "aws4_request");
        hex::encode(hmac(&k, &to_sign))
    }

    /// Signs a request in its headers (`Authorization`). `key` is the full key.
    fn sign(
        &self,
        method: &Method,
        key: &str,
        query: &[(String, String)],
        extra: &[(&str, String)],
        payload_hash: &str,
        now: DateTime<Utc>,
    ) -> Result<Signed> {
        let (scheme, host, path) = self.target(key)?;
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let mut headers: Vec<(String, String)> = vec![
            ("host".into(), host.clone()),
            ("x-amz-content-sha256".into(), payload_hash.into()),
            ("x-amz-date".into(), amz_date),
        ];
        headers.extend(extra.iter().map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_string())));
        headers.sort();
        let canonical_headers: String = headers.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
        let signed: String = headers.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(";");
        let qs = query_string(query);
        let canonical = format!("{method}\n{path}\n{qs}\n{canonical_headers}\n{signed}\n{payload_hash}");
        let sig = self.signature(now, &canonical);
        let auth = format!(
            "AWS4-HMAC-SHA256 Credential={}/{}, SignedHeaders={signed}, Signature={sig}",
            self.access_key,
            self.scope(now)
        );
        headers.retain(|(k, _)| k != "host");
        headers.push(("authorization".into(), auth));
        let url =
            if qs.is_empty() { format!("{scheme}://{host}{path}") } else { format!("{scheme}://{host}{path}?{qs}") };
        Ok(Signed { url, headers })
    }

    /// A URL anyone holding it may use for `method` on the object for `expires`
    /// seconds (1 to 7 days' worth), with no other credentials. `key` is relative.
    pub fn presign(&self, method: Method, key: &str, expires: u64) -> Result<String> {
        self.presign_at(method, key, expires, Utc::now())
    }

    fn presign_at(&self, method: Method, key: &str, expires: u64, now: DateTime<Utc>) -> Result<String> {
        let (scheme, host, path) = self.target(&self.full_key(key))?;
        let query = vec![
            ("X-Amz-Algorithm".to_string(), "AWS4-HMAC-SHA256".to_string()),
            ("X-Amz-Credential".into(), format!("{}/{}", self.access_key, self.scope(now))),
            ("X-Amz-Date".into(), now.format("%Y%m%dT%H%M%SZ").to_string()),
            ("X-Amz-Expires".into(), expires.clamp(1, 604_800).to_string()),
            ("X-Amz-SignedHeaders".into(), "host".into()),
        ];
        let qs = query_string(&query);
        let canonical = format!("{method}\n{path}\n{qs}\nhost:{host}\n\nhost\nUNSIGNED-PAYLOAD");
        let sig = self.signature(now, &canonical);
        Ok(format!("{scheme}://{host}{path}?{qs}&X-Amz-Signature={sig}"))
    }

    async fn send(
        &self,
        method: Method,
        key: &str,
        query: &[(String, String)],
        extra: &[(&str, String)],
        body: Option<Vec<u8>>,
        timeout: Option<Duration>,
    ) -> Result<reqwest::Response> {
        let hash = body.as_deref().map(sha256_hex).unwrap_or_else(|| EMPTY_SHA256.to_string());
        let s = self.sign(&method, key, query, extra, &hash, Utc::now())?;
        let mut req = HTTP.request(method, &s.url);
        for (k, v) in &s.headers {
            req = req.header(k.as_str(), v.as_str());
        }
        if let Some(t) = timeout {
            req = req.timeout(t);
        }
        if let Some(b) = body {
            req = req.body(b);
        }
        req.send().await.map_err(|e| anyhow!("could not reach {}: {}", self.endpoint, root_cause(&e)))
    }

    /// The response if it succeeded, else S3's error as text.
    async fn ok(res: reqwest::Response) -> Result<reqwest::Response> {
        if res.status().is_success() {
            return Ok(res);
        }
        let status = res.status();
        let body = res.text().await.unwrap_or_default();
        Err(anyhow!(error_text(status, &body)))
    }

    /// One page of objects under `prefix` (relative). With `folders`, keys below the
    /// next `/` are folded into folders, as a file browser shows them.
    pub async fn list(&self, prefix: &str, folders: bool, token: Option<&str>, max: u32) -> Result<Listing> {
        let mut q = vec![
            ("list-type".to_string(), "2".to_string()),
            ("max-keys".into(), max.clamp(1, 1000).to_string()),
            ("prefix".into(), self.full_key(prefix)),
            ("encoding-type".into(), "url".into()),
        ];
        if folders {
            q.push(("delimiter".into(), "/".into()));
        }
        if let Some(t) = token {
            q.push(("continuation-token".into(), t.into()));
        }
        let res = Self::ok(self.send(Method::GET, "", &q, &[], None, Some(SHORT)).await?).await?;
        let xml = res.text().await?;
        let url_encoded = tag(&xml, "EncodingType").is_some_and(|t| t == "url");
        let decode = |s: &str| {
            let s = unescape(s);
            if url_encoded {
                url_decode(&s)
            } else {
                s
            }
        };
        let strip = |k: String| k.strip_prefix(&self.prefix).map(str::to_string).unwrap_or(k);
        let objects = blocks(&xml, "Contents")
            .into_iter()
            .map(|b| Object {
                key: strip(decode(tag(b, "Key").unwrap_or(""))),
                size: tag(b, "Size").and_then(|s| s.parse().ok()).unwrap_or(0),
                modified: tag(b, "LastModified").unwrap_or("").to_string(),
            })
            .collect();
        let folders = blocks(&xml, "CommonPrefixes")
            .into_iter()
            .filter_map(|b| tag(b, "Prefix").map(|p| strip(decode(p))))
            .collect();
        let truncated = tag(&xml, "IsTruncated") == Some("true");
        let next = tag(&xml, "NextContinuationToken").map(unescape).filter(|_| truncated);
        Ok(Listing { objects, folders, next })
    }

    /// The object's size and type, or None when there is no such object.
    pub async fn head(&self, key: &str) -> Result<Option<Head>> {
        let res = self.send(Method::HEAD, &self.full_key(key), &[], &[], None, Some(SHORT)).await?;
        if res.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !res.status().is_success() {
            bail!(error_text(res.status(), ""));
        }
        let h = res.headers();
        let get = |n: &str| h.get(n).and_then(|v| v.to_str().ok()).map(str::to_string);
        Ok(Some(Head {
            size: get("content-length").and_then(|s| s.parse().ok()).unwrap_or(0),
            content_type: get("content-type"),
            modified: get("last-modified"),
        }))
    }

    /// The object's body, to stream.
    pub async fn get(&self, key: &str) -> Result<reqwest::Response> {
        Self::ok(self.send(Method::GET, &self.full_key(key), &[], &[], None, None).await?).await
    }

    /// Stores a whole object (up to [`MAX_PUT`]; use a [`Writer`] for larger ones).
    pub async fn put(&self, key: &str, data: Vec<u8>, content_type: &str) -> Result<()> {
        let full = self.full_key(key);
        self.put_full(&full, data, content_type).await
    }

    async fn put_full(&self, full: &str, data: Vec<u8>, content_type: &str) -> Result<()> {
        let t = timeout_for(data.len());
        let extra = [("content-type", content_type.to_string())];
        Self::ok(self.send(Method::PUT, full, &[], &extra, Some(data), Some(t)).await?).await.map(|_| ())
    }

    /// Deletes an object; one that is not there counts as deleted.
    pub async fn delete(&self, key: &str) -> Result<()> {
        self.delete_full(&self.full_key(key)).await
    }

    pub async fn delete_full(&self, full: &str) -> Result<()> {
        let res = self.send(Method::DELETE, full, &[], &[], None, Some(SHORT)).await?;
        if res.status() == StatusCode::NOT_FOUND {
            return Ok(());
        }
        Self::ok(res).await.map(|_| ())
    }

    /// Reads an object by its full key (one stored outside the prefix rules, such as a
    /// chat file).
    pub async fn get_full(&self, full: &str) -> Result<reqwest::Response> {
        Self::ok(self.send(Method::GET, full, &[], &[], None, None).await?).await
    }

    async fn create_upload(&self, full: &str, content_type: &str) -> Result<String> {
        let q = [("uploads".to_string(), String::new())];
        let extra = [("content-type", content_type.to_string())];
        let res = Self::ok(self.send(Method::POST, full, &q, &extra, Some(vec![]), Some(SHORT)).await?).await?;
        let xml = res.text().await?;
        tag(&xml, "UploadId").map(unescape).ok_or_else(|| anyhow!("the storage service started no upload"))
    }

    async fn upload_part(&self, full: &str, upload: &str, n: u32, data: Vec<u8>) -> Result<String> {
        let q = [("partNumber".to_string(), n.to_string()), ("uploadId".to_string(), upload.to_string())];
        let t = timeout_for(data.len());
        let res = Self::ok(self.send(Method::PUT, full, &q, &[], Some(data), Some(t)).await?).await?;
        res.headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
            .ok_or_else(|| anyhow!("the storage service gave the part no ETag"))
    }

    async fn complete_upload(&self, full: &str, upload: &str, parts: &[(u32, String)]) -> Result<()> {
        let mut xml = String::from("<CompleteMultipartUpload>");
        for (n, etag) in parts {
            xml.push_str(&format!("<Part><PartNumber>{n}</PartNumber><ETag>{}</ETag></Part>", escape(etag)));
        }
        xml.push_str("</CompleteMultipartUpload>");
        let q = [("uploadId".to_string(), upload.to_string())];
        let extra = [("content-type", "application/xml".to_string())];
        let res =
            self.send(Method::POST, full, &q, &extra, Some(xml.into_bytes()), Some(Duration::from_secs(300))).await?;
        let status = res.status();
        let body = res.text().await.unwrap_or_default();
        // A failure can come with 200 and an error in the body.
        if !status.is_success() || body.contains("<Error>") {
            bail!(error_text(if status.is_success() { StatusCode::BAD_GATEWAY } else { status }, &body));
        }
        Ok(())
    }

    async fn abort_upload(&self, full: &str, upload: &str) {
        let q = [("uploadId".to_string(), upload.to_string())];
        if let Err(e) = self.send(Method::DELETE, full, &q, &[], None, Some(SHORT)).await {
            tracing::warn!("aborting an upload to {}: {e:#}", self.bucket);
        }
    }

    /// Writes an object of any size, a part at a time; `full` is the full key.
    pub fn writer(&self, full: String, content_type: &str) -> Writer {
        Writer {
            bucket: self.clone(),
            key: full,
            content_type: content_type.to_string(),
            buf: Vec::new(),
            upload: None,
            parts: Vec::new(),
            size: 0,
        }
    }
}

/// An object being written: bytes are buffered into [`PART`]-sized parts and sent as
/// a multipart upload, or as one PUT when the whole object fits in one part.
pub struct Writer {
    bucket: Bucket,
    key: String,
    content_type: String,
    buf: Vec<u8>,
    upload: Option<String>,
    parts: Vec<(u32, String)>,
    size: u64,
}

impl Writer {
    pub async fn write(&mut self, mut data: &[u8]) -> Result<()> {
        self.size += data.len() as u64;
        while !data.is_empty() {
            let take = (PART - self.buf.len()).min(data.len());
            self.buf.extend_from_slice(&data[..take]);
            data = &data[take..];
            if self.buf.len() == PART {
                let part = std::mem::replace(&mut self.buf, Vec::with_capacity(PART));
                self.send_part(part).await?;
            }
        }
        Ok(())
    }

    async fn send_part(&mut self, part: Vec<u8>) -> Result<()> {
        let upload = match &self.upload {
            Some(u) => u.clone(),
            None => {
                let u = self.bucket.create_upload(&self.key, &self.content_type).await?;
                self.upload = Some(u.clone());
                u
            }
        };
        let n = self.parts.len() as u32 + 1;
        let etag = self.bucket.upload_part(&self.key, &upload, n, part).await?;
        self.parts.push((n, etag));
        Ok(())
    }

    /// Finishes the object and returns its size.
    pub async fn finish(mut self) -> Result<u64> {
        if self.upload.is_none() {
            let data = std::mem::take(&mut self.buf);
            self.bucket.put_full(&self.key, data, &self.content_type).await?;
            return Ok(self.size);
        }
        if !self.buf.is_empty() {
            let part = std::mem::take(&mut self.buf);
            self.send_part(part).await?;
        }
        let upload = self.upload.clone().expect("checked");
        if let Err(e) = self.bucket.complete_upload(&self.key, &upload, &self.parts).await {
            self.bucket.abort_upload(&self.key, &upload).await;
            return Err(e);
        }
        Ok(self.size)
    }

    /// Gives up: parts already sent are dropped.
    pub async fn abort(self) {
        if let Some(u) = &self.upload {
            self.bucket.abort_upload(&self.key, u).await;
        }
    }
}

/// Time for a request that sends `n` bytes: a minute, plus a minute per 16 MiB.
fn timeout_for(n: usize) -> Duration {
    Duration::from_secs(60 + 60 * (n as u64 >> 24))
}

fn root_cause(e: &reqwest::Error) -> String {
    let mut s = e.to_string();
    let mut src = std::error::Error::source(e);
    while let Some(c) = src {
        s = c.to_string();
        src = c.source();
    }
    s
}

/// What went wrong, from S3's XML error or the status.
fn error_text(status: StatusCode, body: &str) -> String {
    let code = tag(body, "Code").map(unescape);
    let msg = tag(body, "Message").map(unescape);
    let what = match (code.as_deref(), msg) {
        (Some(c), Some(m)) if !m.is_empty() => format!("{c}: {m}"),
        (Some(c), _) => c.to_string(),
        _ => match status {
            StatusCode::FORBIDDEN => "access denied (check the keys and the bucket's permissions)".into(),
            StatusCode::NOT_FOUND => "not found (check the bucket name, region and endpoint)".into(),
            StatusCode::MOVED_PERMANENTLY | StatusCode::TEMPORARY_REDIRECT => {
                "the bucket is in another region or needs another endpoint".into()
            }
            s => s.canonical_reason().unwrap_or("error").to_string(),
        },
    };
    let hint = match code.as_deref() {
        Some("SignatureDoesNotMatch") => " (check the secret key)",
        Some("InvalidAccessKeyId") => " (check the access key)",
        Some("AuthorizationHeaderMalformed") | Some("PermanentRedirect") => " (check the region and endpoint)",
        _ => "",
    };
    format!("the storage service said {}: {what}{hint}", status.as_u16())
}

/// The text of the first `<name>…</name>` in `xml`.
fn tag<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    Some(&xml[start..end])
}

/// The text of every `<name>…</name>` in `xml`, in order.
fn blocks<'a>(xml: &'a str, name: &str) -> Vec<&'a str> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(s) = rest.find(&open) {
        let after = &rest[s + open.len()..];
        let Some(e) = after.find(&close) else { break };
        out.push(&after[..e]);
        rest = &after[e + close.len()..];
    }
    out
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';').filter(|e| *e <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..end];
        let c = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            e if e.starts_with("#x") => u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32),
            e if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match c {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                    Ok(v) => {
                        out.push(v);
                        i += 3;
                    }
                    Err(_) => {
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn aws() -> Bucket {
        Bucket {
            endpoint: "https://s3.amazonaws.com".into(),
            region: "us-east-1".into(),
            bucket: "examplebucket".into(),
            prefix: String::new(),
            path_style: false,
            access_key: "AKIAIOSFODNN7EXAMPLE".into(),
            secret: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(),
        }
    }

    fn may24() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2013, 5, 24, 0, 0, 0).unwrap()
    }

    /// The GET Object example of the SigV4 documentation.
    #[test]
    fn signs_like_the_aws_example() {
        let s =
            aws().sign(&Method::GET, "test.txt", &[], &[("range", "bytes=0-9".into())], EMPTY_SHA256, may24()).unwrap();
        assert_eq!(s.url, "https://examplebucket.s3.amazonaws.com/test.txt");
        let auth = &s.headers.iter().find(|(k, _)| k == "authorization").unwrap().1;
        assert_eq!(
            auth,
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, SignedHeaders=host;range;x-amz-content-sha256;x-amz-date, Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );
    }

    /// The presigned URL example of the SigV4 documentation.
    #[test]
    fn presigns_like_the_aws_example() {
        let url = aws().presign_at(Method::GET, "test.txt", 86400, may24()).unwrap();
        assert!(url.starts_with("https://examplebucket.s3.amazonaws.com/test.txt?X-Amz-Algorithm=AWS4-HMAC-SHA256"));
        assert!(
            url.ends_with("&X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404"),
            "{url}"
        );
    }

    #[test]
    fn path_style_and_prefixes() {
        let b =
            Bucket { endpoint: "http://127.0.0.1:9000".into(), path_style: true, prefix: "team a/".into(), ..aws() };
        let (scheme, host, path) = b.target(&b.full_key("r/1 2.txt")).unwrap();
        assert_eq!((scheme.as_str(), host.as_str()), ("http", "127.0.0.1:9000"));
        assert_eq!(path, "/examplebucket/team%20a/r/1%202.txt");
        assert_eq!(normalize_prefix(" /a/b/ ").unwrap(), "a/b/");
        assert_eq!(normalize_prefix("").unwrap(), "");
        assert!(normalize_prefix("a/../b").is_err());
    }

    #[test]
    fn keys_and_endpoints_are_checked() {
        assert!(check_key("reports/2024.csv").is_ok());
        for bad in ["", "/etc", "a/../b", "./a", "a\nb"] {
            assert!(check_key(bad).is_err(), "{bad:?}");
        }
        assert_eq!(
            normalize_endpoint("https://s3.eu-west-1.amazonaws.com/").unwrap(),
            "https://s3.eu-west-1.amazonaws.com"
        );
        assert!(normalize_endpoint("s3.amazonaws.com").is_err());
        assert!(normalize_endpoint("https://s3.amazonaws.com/bucket").is_err());
        assert!(check_bucket_name("my-bucket.1").is_ok());
        assert!(check_bucket_name("My_Bucket").is_err() && check_bucket_name("ab").is_err());
    }

    #[test]
    fn reads_listings_and_errors() {
        let xml = "<ListBucketResult><EncodingType>url</EncodingType><IsTruncated>true</IsTruncated>\
            <Contents><Key>p/a%20b.txt</Key><Size>12</Size><LastModified>2024-01-01T00:00:00.000Z</LastModified></Contents>\
            <Contents><Key>p/c&amp;d</Key><Size>3</Size></Contents>\
            <CommonPrefixes><Prefix>p/sub/</Prefix></CommonPrefixes>\
            <NextContinuationToken>tok&amp;1</NextContinuationToken></ListBucketResult>";
        assert_eq!(blocks(xml, "Contents").len(), 2);
        assert_eq!(url_decode(&unescape(tag(xml, "Key").unwrap())), "p/a b.txt");
        assert_eq!(unescape("x&lt;&#65;&#x42;&amp;"), "x<AB&");
        assert_eq!(unescape(tag(xml, "NextContinuationToken").unwrap()), "tok&1");
        let e = error_text(
            StatusCode::FORBIDDEN,
            "<Error><Code>SignatureDoesNotMatch</Code><Message>The request signature we calculated does not match</Message></Error>",
        );
        assert!(e.contains("403") && e.contains("SignatureDoesNotMatch") && e.contains("secret key"), "{e}");
        assert!(error_text(StatusCode::NOT_FOUND, "").contains("bucket name"));
        assert_eq!(url_decode("a%2Fb%zz+c%"), "a/b%zz c%");
    }
}
