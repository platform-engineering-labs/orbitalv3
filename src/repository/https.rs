//! A repository that is read over HTTPS.
//!
//! This is how what is public is read: a repository that is published to a
//! bucket or a directory, and served by whatever serves it. Nothing is
//! written this way.

use super::key::ObjectKey;
use super::store::{Got, Size, Source, Tag};
use crate::{Error, Result};
use std::{
    fmt, io,
    sync::{Arc, OnceLock},
    time::Duration,
};
use ureq::{
    Agent,
    http::{Response, StatusCode, header},
    tls::{Certificate, RootCerts, TlsConfig},
};

/// Whose word is taken for who a server is: the certificates this machine
/// trusts, which its administrator may have added to and taken from. They
/// are read once.
///
/// A machine with none, such as a bare container, gets the list that comes
/// with this program instead. That is only for a machine with no list of its
/// own: a server that the machine's list does not vouch for is refused, and
/// the other list is not asked.
///
/// `SSL_CERT_FILE` and `SSL_CERT_DIR` say where the machine's list is, if it
/// is not where it usually is.
pub(crate) fn roots() -> RootCerts {
    static MACHINE: OnceLock<Option<Arc<Vec<Certificate<'static>>>>> = OnceLock::new();
    let machine = MACHINE.get_or_init(|| {
        let found = rustls_native_certs::load_native_certs();
        let certs: Vec<Certificate<'static>> = found
            .certs
            .iter()
            .map(|cert| Certificate::from_der(cert.as_ref()).to_owned())
            .collect();
        (!certs.is_empty()).then(|| Arc::new(certs))
    });
    match machine {
        Some(certs) => RootCerts::Specific(certs.clone()),
        None => RootCerts::WebPki,
    }
}

/// What a reader says who it is with.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum HttpAuth {
    /// Nothing.
    #[default]
    None,
    Basic {
        username: String,
        password: String,
    },
    Bearer(String),
}

// A secret is not written out, whoever asks.
impl fmt::Debug for HttpAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            HttpAuth::None => "None",
            HttpAuth::Basic { .. } => "Basic(redacted)",
            HttpAuth::Bearer(_) => "Bearer(redacted)",
        })
    }
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            match i <= chunk.len() {
                true => out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char),
                false => out.push('='),
            }
        }
    }
    out
}

impl HttpAuth {
    fn header(&self) -> Option<String> {
        match self {
            HttpAuth::None => None,
            HttpAuth::Basic { username, password } => Some(format!(
                "Basic {}",
                base64(format!("{username}:{password}").as_bytes())
            )),
            HttpAuth::Bearer(token) => Some(format!("Bearer {token}")),
        }
    }
}

/// A repository at a URL.
#[derive(Clone, Debug)]
pub struct HttpSource {
    /// The repository's root, without a `/` at its end.
    root: String,
    auth: HttpAuth,
    agent: Agent,
}

impl HttpSource {
    /// The repository whose root is at `url`.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidRepository`] unless the URL is `https://`, a host and
    /// a path, with no user, query or fragment: a secret is not in a URL,
    /// and a repository's objects are under its path. `http://` is taken for
    /// this machine alone, `localhost` and the loopback addresses, where
    /// there is nobody between to listen.
    pub fn new(url: &str, auth: HttpAuth) -> Result<HttpSource> {
        // what is said of a URL is said without the user in it, which may be
        // a secret
        let shown = match url.split_once("://") {
            Some((scheme, rest)) => match rest.split_once('/').map_or(rest, |(host, _)| host) {
                host if host.contains('@') => {
                    let after = &rest[host.rfind('@').unwrap_or(0) + 1..];
                    format!("{scheme}://{after}")
                }
                _ => url.to_string(),
            },
            None => url.to_string(),
        };
        let bad = |why: &str| Error::InvalidRepository(format!("{shown:?} {why}"));
        let (scheme, rest) = url.split_once("://").ok_or_else(|| bad("is not a URL"))?;
        let (authority, _) = rest.split_once('/').unwrap_or((rest, ""));
        if authority.is_empty() {
            return Err(bad("has no host"));
        }
        if authority.contains('@') {
            return Err(bad(
                "contains user information: credentials cannot be given in a URL",
            ));
        }
        if rest.contains(['?', '#']) {
            return Err(bad("must not contain a query or fragment"));
        }
        if url.chars().any(|c| c.is_control() || c == ' ') {
            return Err(bad("must not contain spaces or control characters"));
        }
        let host = match authority.strip_prefix('[') {
            Some(v6) => v6.split(']').next().unwrap_or_default(),
            None => authority
                .rsplit_once(':')
                .map_or(authority, |(host, _)| host),
        };
        match scheme {
            "https" => {}
            "http" if matches!(host, "localhost" | "127.0.0.1" | "::1") => {}
            "http" => {
                return Err(bad("must use https: http is allowed only for localhost"));
            }
            _ => return Err(bad("is not an https URL")),
        }
        // The machine's certificates are read only where a server is to be
        // verified against them: a server of this machine's own, over http,
        // is not, and reading them asks the system, which on a Mac is the
        // keychain and can be slow to answer.
        let tls = match scheme {
            "https" => TlsConfig::builder().root_certs(roots()).build(),
            _ => TlsConfig::builder().build(),
        };
        let agent = Agent::config_builder()
            // a status is looked at here, and is not an error of the client's
            .http_status_as_error(false)
            .https_only(scheme == "https")
            .tls_config(tls)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_per_read(Some(Duration::from_secs(60)))
            .user_agent(concat!("orbital/", env!("CARGO_PKG_VERSION")))
            .build()
            .new_agent();
        Ok(HttpSource {
            root: url.trim_end_matches('/').to_string(),
            auth,
            agent,
        })
    }

    fn url(&self, key: &ObjectKey) -> String {
        format!("{}/{key}", self.root)
    }

    /// Ask for the object under `key`. `Ok(None)` if there is none.
    fn ask(
        &self,
        head: bool,
        key: &ObjectKey,
        known: Option<&Tag>,
    ) -> Result<Option<Response<ureq::Body>>> {
        let url = self.url(key);
        let failed = |why: String| Error::Io(io::Error::other(format!("{url}: {why}")));
        let mut request = match head {
            true => self.agent.head(&url),
            false => self.agent.get(&url),
        };
        if let Some(auth) = self.auth.header() {
            request = request.header(header::AUTHORIZATION, auth);
        }
        if let Some(tag) = known {
            request = request.header(header::IF_NONE_MATCH, &tag.0);
        }
        let response = request.call().map_err(|error| failed(error.to_string()))?;
        match response.status() {
            StatusCode::OK | StatusCode::NOT_MODIFIED => Ok(Some(response)),
            StatusCode::NOT_FOUND | StatusCode::GONE => Ok(None),
            // What serves a bucket says this of an object that is not
            // there, to a reader that may not list it.
            StatusCode::FORBIDDEN if self.auth == HttpAuth::None => Ok(None),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                Err(Error::AccessDenied(format!("{url}: {}", response.status())))
            }
            status => Err(failed(status.to_string())),
        }
    }

    fn copy(response: Response<ureq::Body>, to: &mut dyn io::Write) -> Result<()> {
        // an archive is as large as it is: nothing here says how large
        let mut body = response
            .into_body()
            .into_with_config()
            .limit(u64::MAX)
            .reader();
        io::copy(&mut body, to)?;
        Ok(())
    }
}

impl Source for HttpSource {
    fn read(&self, key: &ObjectKey, to: &mut dyn io::Write) -> Result<bool> {
        match self.ask(false, key, None)? {
            Some(response) => HttpSource::copy(response, to).map(|()| true),
            None => Ok(false),
        }
    }

    fn read_versioned(
        &self,
        key: &ObjectKey,
        known: Option<&Tag>,
        to: &mut dyn io::Write,
    ) -> Result<Got> {
        let Some(response) = self.ask(false, key, known)? else {
            return Ok(Got::Missing);
        };
        if response.status() == StatusCode::NOT_MODIFIED {
            return Ok(Got::Unchanged);
        }
        // Without a tag there is no telling one version from the next, and
        // the object is fetched each time.
        let tag = response
            .headers()
            .get(header::ETAG)
            .and_then(|tag| tag.to_str().ok())
            .filter(|tag| !tag.is_empty())
            .map(|tag| Tag(tag.to_string()));
        HttpSource::copy(response, to)?;
        Ok(Got::Found(tag))
    }

    fn size(&self, key: &ObjectKey) -> Result<Size> {
        Ok(match self.ask(true, key, None)? {
            None => Size::Missing,
            Some(response) => {
                let length = response.headers().get(header::CONTENT_LENGTH);
                match length.and_then(|length| length.to_str().ok()?.parse().ok()) {
                    Some(bytes) => Size::Known(bytes),
                    // it is there, and how big it is is not said
                    None => Size::Unknown,
                }
            }
        })
    }
}
