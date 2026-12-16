use windows_sys::Win32::Security::Credentials::*;
use zeroize::{Zeroize, Zeroizing};

fn target(key: &str) -> Vec<u16> {
    format!("Posta/{key}\0").encode_utf16().collect()
}

pub fn save(key: &str, password: &str) -> bool {
    if password.is_empty() || password.len() > 2560 {
        return false;
    }
    let mut name = target(key);
    let mut data = Zeroizing::new(password.as_bytes().to_vec());
    // CredWrite copies the blob before returning. The user-specific target uses a random id.
    unsafe {
        let mut value: CREDENTIALW = std::mem::zeroed();
        value.Type = CRED_TYPE_GENERIC;
        value.Persist = CRED_PERSIST_LOCAL_MACHINE;
        value.TargetName = name.as_mut_ptr();
        value.CredentialBlob = data.as_mut_ptr();
        value.CredentialBlobSize = data.len() as u32;
        CredWriteW(&value, 0) != 0
    }
}

pub fn read(key: &str) -> Option<Zeroizing<String>> {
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
            let result = std::str::from_utf8(bytes)
                .ok()
                .map(|s| Zeroizing::new(s.to_owned()));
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
