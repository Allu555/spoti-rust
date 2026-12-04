//! Encrypted storage for the YouTube session.
//!
//! The cookies are encrypted with Windows DPAPI (`CryptProtectData`): only the same Windows user
//! on this machine can decrypt the file, with no key for us to manage or leak. The plaintext
//! exists only in memory. Nothing here logs cookie values.

use anyhow::{anyhow, bail, Result};
use std::path::PathBuf;
use ytm::Auth;

/// Extra secret mixed into the encryption so another program running as the same user can't
/// decrypt this file with a bare `CryptUnprotectData` call.
const ENTROPY: &[u8] = b"BitChord-session-v1";

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("SpotRust")
}

fn session_path() -> PathBuf {
    data_dir().join("session.bin")
}

/// The browser profile shared by the sign-in window and the web player (Edge WebView2 encrypts its own
/// cookies there). Created by sign-in, deleted by sign-out.
pub fn webview_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("SpotRust").join("web-profile")
}

#[cfg(windows)]
mod dpapi {
    use super::*;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    fn blob(d: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB { cbData: d.len() as u32, pbData: d.as_ptr() as *mut u8 }
    }

    pub fn protect(data: &[u8]) -> Result<Vec<u8>> {
        unsafe {
            let (inb, ent) = (blob(data), blob(ENTROPY));
            let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
            if CryptProtectData(&inb, std::ptr::null(), &ent, std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out) == 0 {
                bail!("Windows could not encrypt the session");
            }
            let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            LocalFree(out.pbData as *mut _);
            Ok(v)
        }
    }

    pub fn unprotect(data: &[u8]) -> Result<Vec<u8>> {
        unsafe {
            let (inb, ent) = (blob(data), blob(ENTROPY));
            let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
            if CryptUnprotectData(&inb, std::ptr::null_mut(), &ent, std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out) == 0 {
                bail!("Windows could not decrypt the saved session (different user or machine?)");
            }
            let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            LocalFree(out.pbData as *mut _);
            Ok(v)
        }
    }
}

#[cfg(not(windows))]
mod dpapi {
    use super::*;
    pub fn protect(_: &[u8]) -> Result<Vec<u8>> {
        bail!("secure session storage is only implemented on Windows")
    }
    pub fn unprotect(_: &[u8]) -> Result<Vec<u8>> {
        bail!("secure session storage is only implemented on Windows")
    }
}

/// Encrypt and save the cookies. Written to a temp file first so a crash can't corrupt a good session.
pub fn save(cookies: &[(String, String)], authuser: u32) -> Result<()> {
    let plain = serde_json::to_vec(&serde_json::json!({"v": 1, "authuser": authuser, "cookies": cookies}))?;
    let enc = dpapi::protect(&plain)?;
    std::fs::create_dir_all(data_dir())?;
    let tmp = session_path().with_extension("tmp");
    std::fs::write(&tmp, enc)?;
    std::fs::rename(&tmp, session_path())?;
    Ok(())
}

/// `Ok(None)` when nobody is signed in; an error when a saved session can't be read.
pub fn load() -> Result<Option<Auth>> {
    let enc = match std::fs::read(session_path()) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let plain = dpapi::unprotect(&enc)?;
    let v: serde_json::Value = serde_json::from_slice(&plain)?;
    let cookies: Vec<(String, String)> = v["cookies"]
        .as_array()
        .ok_or_else(|| anyhow!("saved session is malformed"))?
        .iter()
        .filter_map(|p| Some((p[0].as_str()?.to_string(), p[1].as_str()?.to_string())))
        .collect();
    Ok(Auth::from_cookies(&cookies, v["authuser"].as_u64().unwrap_or(0) as u32))
}

/// Forget the session: delete the encrypted file and the login window's browser profile.
pub fn clear() {
    let _ = std::fs::remove_file(session_path());
    let _ = std::fs::remove_dir_all(webview_dir());
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn session_round_trips_encrypted() {
        let dir = std::env::temp_dir().join(format!("bc-test-{}", std::process::id()));
        std::env::set_var("APPDATA", &dir);
        let ck: Vec<(String, String)> = [("SAPISID", "sap-secret-value"), ("SID", "sid-secret-value")]
            .iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        save(&ck, 0).unwrap();
        let raw = std::fs::read(session_path()).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("sap-secret-value"), "file must not hold plaintext");
        assert!(load().unwrap().is_some());
        clear();
        assert!(load().unwrap().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
