use windows_sys::Win32::Security::Credentials::*;
use zeroize::{Zeroize, Zeroizing};

#[derive(Clone, Default)]
pub struct Passwords {
    pub incoming: Zeroizing<String>,
    pub outgoing: Zeroizing<String>,
}

impl Passwords {
    pub fn smtp(&self) -> &Zeroizing<String> {
        if self.outgoing.is_empty() {
            &self.incoming
        } else {
            &self.outgoing
        }
    }

    pub fn valid(&self) -> bool {
        !self.incoming.is_empty()
            && !self.incoming.contains(['\r', '\n', '\0'])
            && !self.outgoing.contains(['\r', '\n', '\0'])
    }

    // Existing entries are plain UTF-8. A non-UTF-8 tag keeps a pair from being
    // interpreted as a shared password by older clients. Neither input permits NUL.
    fn encode(&self) -> Zeroizing<Vec<u8>> {
        if self.outgoing.is_empty() {
            return Zeroizing::new(self.incoming.as_bytes().to_vec());
        }
        let mut blob = Zeroizing::new(Vec::with_capacity(
            self.incoming.len() + self.outgoing.len() + 2,
        ));
        blob.push(0xff);
        blob.extend_from_slice(self.incoming.as_bytes());
        blob.push(0);
        blob.extend_from_slice(self.outgoing.as_bytes());
        blob
    }

    fn decode(blob: &[u8]) -> Option<Self> {
        let (incoming, outgoing) = if let Some(pair) = blob.strip_prefix(&[0xff]) {
            let (incoming, outgoing) = std::str::from_utf8(pair).ok()?.split_once('\0')?;
            if outgoing.is_empty() {
                return None;
            }
            (incoming, outgoing)
        } else {
            (std::str::from_utf8(blob).ok()?, "")
        };
        let passwords = Self {
            incoming: Zeroizing::new(incoming.to_owned()),
            outgoing: Zeroizing::new(outgoing.to_owned()),
        };
        passwords.valid().then_some(passwords)
    }
}

#[cfg(test)]
impl From<&str> for Passwords {
    fn from(incoming: &str) -> Self {
        Self {
            incoming: Zeroizing::new(incoming.to_owned()),
            ..Self::default()
        }
    }
}

#[cfg(feature = "e2e-test")]
fn custom_prefix() -> Option<&'static str> {
    static PREFIX: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    PREFIX
        .get_or_init(|| {
            std::env::var("POSTA_E2E_VAULT_PREFIX")
                .ok()
                .map(|value| value.trim().trim_end_matches('/').to_owned())
                .filter(|value| !value.is_empty())
        })
        .as_deref()
}

fn target(key: &str) -> Vec<u16> {
    #[cfg(feature = "e2e-test")]
    if let Some(prefix) = custom_prefix() {
        return format!("{prefix}/{key}\0").encode_utf16().collect();
    }
    format!("Posta/{key}\0").encode_utf16().collect()
}

fn persist_scope() -> CRED_PERSIST {
    #[cfg(feature = "e2e-test")]
    if custom_prefix().is_some() {
        return CRED_PERSIST_SESSION;
    }
    CRED_PERSIST_LOCAL_MACHINE
}

pub fn save(key: &str, passwords: &Passwords) -> bool {
    let mut data = passwords.encode();
    if data.is_empty() || data.len() > 2560 {
        return false;
    }
    let mut name = target(key);
    // CredWrite copies the blob before returning. The user-specific target uses a random id.
    unsafe {
        let mut value: CREDENTIALW = std::mem::zeroed();
        value.Type = CRED_TYPE_GENERIC;
        value.Persist = persist_scope();
        value.TargetName = name.as_mut_ptr();
        value.CredentialBlob = data.as_mut_ptr();
        value.CredentialBlobSize = data.len() as u32;
        CredWriteW(&value, 0) != 0
    }
}

pub fn read(key: &str) -> Option<Passwords> {
    let name = target(key);
    let mut data = std::ptr::null_mut();
    // The allocation belongs to CredReadW and must be released even for malformed blobs.
    unsafe {
        if CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut data) == 0 {
            return None;
        }
        let secret = if (*data).CredentialBlob.is_null() {
            None
        } else {
            let bytes = std::slice::from_raw_parts_mut(
                (*data).CredentialBlob,
                (*data).CredentialBlobSize as usize,
            );
            let result = Passwords::decode(bytes);
            bytes.zeroize();
            result
        };
        CredFree(data.cast());
        secret
    }
}

pub fn remove(key: &str) -> bool {
    let name = target(key);
    unsafe {
        CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) != 0
            || windows_sys::Win32::Foundation::GetLastError()
                == windows_sys::Win32::Foundation::ERROR_NOT_FOUND
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_and_separate_credentials_round_trip_without_ambiguous_fallback() {
        let mut passwords = Passwords::decode(b"shared").unwrap();
        assert!(passwords.smtp().as_str() == "shared");
        assert!(passwords.encode().as_slice() == b"shared");
        passwords.outgoing = Zeroizing::new("独立授权码".to_owned());
        let restored = Passwords::decode(&passwords.encode()).unwrap();
        assert!(restored.incoming.as_str() == "shared");
        assert!(restored.smtp().as_str() == "独立授权码");
        for broken in [
            b"\xffonly".as_slice(),
            b"\xffa\0",
            b"\xff\0b",
            b"\xffa\0b\0c",
            b"a\nb",
            b"a\0b",
        ] {
            assert!(Passwords::decode(broken).is_none());
        }
    }
}
