//! Passwords that somebody has typed.
//!
//! The system keeps them if it has a place for that: the keychain of macOS, or
//! the Credential Manager of Windows. They are never in Sampan's own files.
//! Where there is no such place, they are forgotten when the program ends.

use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
pub struct Vault {
    /// Whether the system may be asked. Tests and the server never do that.
    is_open: AtomicBool,
    typed: Mutex<HashMap<String, String>>,
}

impl Vault {
    /// From now on passwords can outlast the program.
    pub fn open(&self) {
        self.is_open
            .store(cfg!(any(target_os = "macos", windows)), Ordering::Relaxed);
    }

    /// Whether passwords can be kept for the next time.
    pub fn can_keep(&self) -> bool {
        self.is_open.load(Ordering::Relaxed)
    }

    /// Whether a password was typed, or has been asked for, since the start.
    pub fn is_typed(&self, account: &str) -> bool {
        self.typed.lock().contains_key(account)
    }

    /// A password that was typed before, or one that the system has.
    pub fn get(&self, account: &str, is_kept: bool) -> Option<String> {
        if let Some(typed) = self.typed.lock().get(account) {
            return Some(typed.clone());
        }
        let kept = (is_kept && self.can_keep())
            .then(|| system::get(account))
            .flatten()?;
        self.typed.lock().insert(account.to_owned(), kept.clone());
        Some(kept)
    }

    /// Remembers a password, and says whether it will be there the next time.
    pub fn put(&self, account: &str, password: &str, keep: bool) -> bool {
        self.typed.lock().insert(account.to_owned(), password.to_owned());
        if !self.can_keep() {
            return false;
        }
        if !keep {
            system::remove(account);
            return false;
        }
        system::put(account, password);
        // The system can refuse it in many ways. What counts is what it gives back.
        system::get(account).as_deref() == Some(password)
    }

    pub fn forget(&self, account: &str, is_kept: bool) {
        self.typed.lock().remove(account);
        if is_kept && self.can_keep() {
            system::remove(account);
        }
    }
}

/// A name for an entry that needs no quotes anywhere.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
fn simple(account: &str) -> String {
    account
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\'' | '"' | '\\') {
                '_'
            } else {
                c
            }
        })
        .collect()
}

/// Asks the program that comes with macOS. An entry it has made can be read
/// again without a question, also after Sampan was updated.
#[cfg(target_os = "macos")]
mod system {
    use std::io::Write;
    use std::process::{Command, Stdio};

    const PROGRAM: &str = "/usr/bin/security";

    pub fn put(account: &str, password: &str) {
        let hex: String = password.bytes().map(|b| format!("{b:02x}")).collect();
        let line = format!(
            "add-generic-password -U -s Sampan -a '{}' -X {hex}\n",
            super::simple(account)
        );
        // Others can see the arguments of a program, but not its input.
        let child = Command::new(PROGRAM)
            .arg("-i")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if let Ok(mut child) = child {
            if let Some(mut input) = child.stdin.take() {
                let _ = input.write_all(line.as_bytes());
            }
            let _ = child.wait();
        }
    }

    pub fn get(account: &str) -> Option<String> {
        let output = Command::new(PROGRAM)
            .args(["find-generic-password", "-s", "Sampan", "-a"])
            .arg(super::simple(account))
            .arg("-g")
            .stdin(Stdio::null())
            .output()
            .ok()?;
        super::shown_password(&String::from_utf8_lossy(&output.stderr)).filter(|_| output.status.success())
    }

    pub fn remove(account: &str) {
        let _ = Command::new(PROGRAM)
            .args(["delete-generic-password", "-s", "Sampan", "-a"])
            .arg(super::simple(account))
            .stdin(Stdio::null())
            .output();
    }
}

/// Reads `password: "text"`, or `password: 0x6162  "ab"` if there is more than
/// plain letters in it.
#[cfg(any(target_os = "macos", test))]
fn shown_password(text: &str) -> Option<String> {
    let line = text.lines().find_map(|l| l.strip_prefix("password: "))?;
    let Some(rest) = line.strip_prefix("0x") else {
        return Some(line.strip_prefix('"')?.strip_suffix('"')?.to_owned());
    };
    let hex = rest.split_whitespace().next()?;
    let bytes: Option<Vec<u8>> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok())
        .collect();
    String::from_utf8(bytes?).ok()
}

#[cfg(windows)]
mod system {
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
        CredWriteW,
    };

    /// The name of an entry, with the zero that ends it.
    fn target(account: &str) -> Vec<u16> {
        format!("Sampan/{}", super::simple(account))
            .encode_utf16()
            .chain([0])
            .collect()
    }

    pub fn put(account: &str, password: &str) {
        let mut name = target(account);
        let mut blob: Vec<u8> = password.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: name.as_mut_ptr(),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..CREDENTIALW::default()
        };
        // SAFETY: all pointers are to buffers that outlive the call, or null.
        unsafe {
            CredWriteW(&credential, 0);
        }
    }

    pub fn get(account: &str) -> Option<String> {
        let name = target(account);
        let mut found: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: the name ends with a zero. What is returned belongs to us
        // until it is freed, and its blob has as many bytes as it says.
        unsafe {
            if CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) == 0 || found.is_null() {
                return None;
            }
            let credential = &*found;
            let blob = if credential.CredentialBlob.is_null() {
                &[]
            } else {
                std::slice::from_raw_parts(credential.CredentialBlob, credential.CredentialBlobSize as usize)
            };
            let units: Vec<u16> = blob
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect();
            CredFree(found.cast());
            String::from_utf16(&units).ok()
        }
    }

    pub fn remove(account: &str) {
        // SAFETY: the name ends with a zero.
        unsafe {
            CredDeleteW(target(account).as_ptr(), CRED_TYPE_GENERIC, 0);
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod system {
    pub fn put(_: &str, _: &str) {}

    pub fn get(_: &str) -> Option<String> {
        None
    }

    pub fn remove(_: &str) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_keychain_shows_is_read() {
        let shown = |line: &str| shown_password(&format!("keychain: \"x\"\npassword: {line}\n"));
        assert_eq!(shown("\"secret\"").as_deref(), Some("secret"));
        assert_eq!(shown("\"a\"b\"").as_deref(), Some("a\"b"));
        assert_eq!(shown("\"\"").as_deref(), Some(""));
        assert_eq!(
            shown("0xE5AF86E7A081  \"\\345\\257\\206\\347\\240\\201\"").as_deref(),
            Some("密码")
        );
        assert_eq!(shown_password("security: not found"), None);
        assert_eq!(simple("a'b\\c\n\"订单:x\""), "a_b_c__订单:x_");
    }

    #[test]
    fn without_the_system_passwords_last_until_the_end() {
        let vault = Vault::default();
        assert!(!vault.put("a", "1", true), "nothing is kept");
        assert_eq!(vault.get("a", true).as_deref(), Some("1"));
        vault.forget("a", true);
        assert_eq!(vault.get("a", true), None);
    }
}
