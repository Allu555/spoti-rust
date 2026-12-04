//! Credentials for a signed-in YouTube session.
//!
//! The cookies are the user's own, captured from the real Google login page. They are only ever
//! attached to requests to YouTube's API hosts (see `Client`), never logged, and `Debug`
//! prints nothing but a placeholder.

use sha1::{Digest, Sha1};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone)]
pub struct Auth {
    cookie_header: String,
    sapisid: String,
    /// Which of the browser's logged-in Google accounts to act as (`X-Goog-AuthUser`).
    pub authuser: u32,
}

impl std::fmt::Debug for Auth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Auth(<redacted>, authuser={})", self.authuser)
    }
}

impl Auth {
    /// Build from `(name, value)` cookie pairs. `None` unless they hold a real session
    /// (SAPISID plus an SID cookie).
    pub fn from_cookies(cookies: &[(String, String)], authuser: u32) -> Option<Auth> {
        let get = |n: &str| cookies.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
        let sapisid = get("SAPISID").or_else(|| get("__Secure-3PAPISID"))?;
        get("SID").or_else(|| get("__Secure-3PSID"))?;
        let cookie_header = cookies.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ");
        Some(Auth { cookie_header, sapisid, authuser })
    }

    /// `SAPISIDHASH <unix-time>_<sha1("<unix-time> <SAPISID> <origin>")>`
    pub fn sapisidhash(&self, origin: &str) -> String {
        let ts = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let mut h = Sha1::new();
        h.update(format!("{ts} {} {origin}", self.sapisid).as_bytes());
        let digest: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        format!("SAPISIDHASH {ts}_{digest}")
    }

    /// Headers to add to a request whose `Origin` is `origin`.
    pub fn headers(&self, origin: &str) -> Vec<(&'static str, String)> {
        vec![
            ("Cookie", self.cookie_header.clone()),
            ("Authorization", self.sapisidhash(origin)),
            ("X-Goog-AuthUser", self.authuser.to_string()),
            ("X-Origin", origin.to_string()),
        ]
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AccountInfo {
    pub name: String,
    pub photo: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn needs_a_real_session() {
        assert!(Auth::from_cookies(&c(&[("VISITOR_INFO1_LIVE", "x")]), 0).is_none());
        assert!(Auth::from_cookies(&c(&[("SAPISID", "a")]), 0).is_none());
        assert!(Auth::from_cookies(&c(&[("SAPISID", "a"), ("SID", "b")]), 0).is_some());
    }

    #[test]
    fn hash_shape_and_redaction() {
        let a = Auth::from_cookies(&c(&[("SAPISID", "secret-sapisid"), ("SID", "secret-sid")]), 2).unwrap();
        let h = a.sapisidhash("https://music.youtube.com");
        let rest = h.strip_prefix("SAPISIDHASH ").unwrap();
        let (ts, hex) = rest.split_once('_').unwrap();
        assert!(ts.parse::<u64>().is_ok());
        assert_eq!(hex.len(), 40);
        assert!(!h.contains("secret"));
        let dbg = format!("{a:?}");
        assert!(!dbg.contains("secret"), "{dbg}");
        assert!(a.headers("https://music.youtube.com").iter().any(|(k, v)| *k == "X-Goog-AuthUser" && v == "2"));
    }
}
