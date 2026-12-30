//! keytar uses service/account attributes in Secret Service and UTF-8 blobs
//! with a slash-separated target in Windows Credential Manager.
use std::{
    io::Write,
    process::{Command, Stdio},
};

const SERVICE: &str = "mcms-cli";
fn security() -> Option<String> {
    crate::env("MCMS_CLI_SECURITY_COMMAND").or_else(|| {
        (cfg!(target_os = "macos") && std::path::Path::new("/usr/bin/security").exists())
            .then(|| "/usr/bin/security".into())
    })
}
fn secret_tool() -> Option<&'static str> {
    if cfg!(target_os = "linux") {
        ["/usr/bin/secret-tool", "/bin/secret-tool"]
            .into_iter()
            .find(|s| std::path::Path::new(s).is_file())
    } else {
        None
    }
}
pub fn available() -> bool {
    security().is_some() || secret_tool().is_some() || cfg!(windows)
}
pub fn read(account: &str, verbose: bool) -> Option<String> {
    let mut cmd = if let Some(bin) = security() {
        let mut c = Command::new(bin);
        c.args(["find-generic-password", "-s", SERVICE, "-a", account, "-w"]);
        c
    } else {
        #[cfg(windows)]
        return windows::read(account);
        #[cfg(not(windows))]
        {
            let mut c = Command::new(secret_tool()?);
            c.args(["lookup", "service", SERVICE, "account", account]);
            c
        }
    };
    let out = cmd
        .env_remove("MICROCMS_API_KEY")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        if verbose && out.status.code() != Some(44) {
            eprintln!(
                "[auth-store] security find-generic-password failed for {account}: exit {}",
                out.status.code().unwrap_or(-1)
            )
        }
        return None;
    }
    String::from_utf8(out.stdout)
        .ok()
        .map(|s| s.trim_end_matches(['\r', '\n']).to_string())
        .filter(|s| !s.is_empty())
}
pub fn save(account: &str, key: &str) -> bool {
    if key.contains(['\r', '\n', '\0']) {
        return false;
    }
    let (mut cmd, input) = if let Some(bin) = security() {
        let mut cmd = Command::new(bin);
        cmd.arg("-i");
        let escaped = key.replace('\\', "\\\\").replace('"', "\\\"");
        (
            cmd,
            format!("add-generic-password -U -s \"{SERVICE}\" -a \"{account}\" -w \"{escaped}\"\n"),
        )
    } else if let Some(bin) = secret_tool() {
        let mut cmd = Command::new(bin);
        cmd.args([
            "store",
            "--label",
            &format!("{SERVICE}/{account}"),
            "service",
            SERVICE,
            "account",
            account,
        ]);
        (cmd, key.to_string())
    } else {
        #[cfg(windows)]
        return windows::save(account, key);
        #[cfg(not(windows))]
        return false;
    };
    let Ok(mut child) = cmd
        .env_remove("MICROCMS_API_KEY")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let sent = child
        .stdin
        .take()
        .is_some_and(|mut i| i.write_all(input.as_bytes()).is_ok());
    child.wait().is_ok_and(|s| s.success()) && sent
}
#[cfg(windows)]
mod windows {
    use windows_sys::Win32::Security::Credentials::*;
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }
    pub fn read(account: &str) -> Option<String> {
        let name = wide(&format!("mcms-cli/{account}"));
        let mut ptr = std::ptr::null_mut();
        // CredRead owns the allocation until the matching CredFree below.
        unsafe {
            if CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut ptr) == 0 {
                return None;
            }
            let cred = &*ptr;
            let result = if cred.CredentialBlobSize > 0 && !cred.CredentialBlob.is_null() {
                let b = std::slice::from_raw_parts(
                    cred.CredentialBlob,
                    cred.CredentialBlobSize as usize,
                );
                String::from_utf8(b.to_vec()).ok()
            } else {
                None
            };
            CredFree(ptr.cast());
            result
        }
    }
    pub fn save(account: &str, key: &str) -> bool {
        let mut name = wide(&format!("mcms-cli/{account}"));
        let mut user = wide(account);
        let Ok(size) = key.len().try_into() else {
            return false;
        };
        let cred = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: name.as_mut_ptr(),
            UserName: user.as_mut_ptr(),
            CredentialBlobSize: size,
            CredentialBlob: key.as_ptr().cast_mut(),
            Persist: CRED_PERSIST_ENTERPRISE,
            ..Default::default()
        };
        // CredWriteW copies the UTF-8 bytes synchronously, as keytar did.
        unsafe { CredWriteW(&cred, 0) != 0 }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Removes the test entry even if an assertion fails.
        struct Entry(String);
        impl Drop for Entry {
            fn drop(&mut self) {
                let name = wide(&format!("mcms-cli/{}", self.0));
                unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) };
            }
        }

        #[test]
        fn a_saved_key_is_read_back_from_credential_manager() {
            // Leave the credential store of a developer's PC alone.
            if std::env::var_os("CI").is_none() {
                eprintln!("skipped: runs only in CI");
                return;
            }
            let entry = Entry(format!("test-{}", std::process::id()));
            assert_eq!(read(&entry.0), None);
            for key in ["first-dummy-key", "second-ダミー"] {
                assert!(save(&entry.0, key));
                assert_eq!(read(&entry.0).as_deref(), Some(key));
            }
            // Check the stored fields that other versions rely on.
            let name = wide(&format!("mcms-cli/{}", entry.0));
            let mut ptr = std::ptr::null_mut();
            unsafe {
                assert_ne!(CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut ptr), 0);
                let (kind, persist) = ((*ptr).Type, (*ptr).Persist);
                CredFree(ptr.cast());
                assert_eq!((kind, persist), (1, 3));
            }
        }
    }
}
