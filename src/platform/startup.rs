use std::{ffi::OsString, io, os::windows::ffi::OsStrExt, path::Path, ptr};
use windows_sys::{
    Win32::{
        Foundation::{
            ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, ERROR_UNSUPPORTED_TYPE,
        },
        System::Registry::{
            HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
            RegSetKeyValueW,
        },
    },
    core::w,
};

const RUN: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: *const u16 = w!("Posta");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Startup {
    Off,
    Window,
    Tray,
}

fn command(exe: &Path, silent: bool) -> Vec<u16> {
    let mut value = OsString::from("\"");
    value.push(exe);
    value.push(if silent { "\" --tray" } else { "\"" });
    value.encode_wide().chain([0]).collect()
}

fn classify(exe: &Path, value: &[u16]) -> io::Result<Startup> {
    if value == command(exe, false) {
        Ok(Startup::Window)
    } else if value == command(exe, true) {
        Ok(Startup::Tray)
    } else {
        Err(io::ErrorKind::AlreadyExists.into())
    }
}

fn read(exe: &Path) -> io::Result<Startup> {
    // A longer command than the tray variant cannot belong to this installation.
    let mut value = vec![0u16; command(exe, true).len()];
    let mut bytes = size_of_val(value.as_slice()) as u32;
    // The names are NUL-terminated. The buffer and its byte count live through the call.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            value.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    match status {
        ERROR_FILE_NOT_FOUND => Ok(Startup::Off),
        ERROR_MORE_DATA | ERROR_UNSUPPORTED_TYPE => Err(io::ErrorKind::AlreadyExists.into()),
        ERROR_SUCCESS if bytes.is_multiple_of(2) => classify(exe, &value[..bytes as usize / 2]),
        ERROR_SUCCESS => Err(io::ErrorKind::InvalidData.into()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

pub fn current() -> io::Result<Startup> {
    #[cfg(feature = "e2e-test")]
    if std::env::var_os("POSTA_E2E_ISOLATE_STARTUP").is_some_and(|v| v == "1") {
        return Ok(Startup::Off);
    }
    read(&std::env::current_exe()?)
}

pub fn set(enabled: bool, silent: bool) -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let previous = read(&exe)?;
    let status = if enabled {
        let value = command(&exe, silent);
        // Include the terminating NUL in the REG_SZ byte count.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                NAME,
                REG_SZ,
                value.as_ptr().cast(),
                size_of_val(value.as_slice()) as u32,
            )
        }
    } else if previous != Startup::Off {
        // Only remove one of the two commands accepted by read().
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) }
    } else {
        return Ok(());
    };
    if status == ERROR_SUCCESS || (!enabled && status == ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_recognizes_this_installations_window_and_tray_commands() {
        let path = Path::new(r"C:\邮件 工具\posta.exe");
        for (entry, expected) in [
            (r#""C:\邮件 工具\posta.exe""#, Startup::Window),
            (r#""C:\邮件 工具\posta.exe" --tray"#, Startup::Tray),
        ] {
            let value = entry.encode_utf16().chain([0]).collect::<Vec<_>>();
            assert_eq!(classify(path, &value).unwrap(), expected);
        }
        for other in [
            r#""C:\Other\posta.exe""#,
            r#""C:\邮件 工具\posta.exe" --other"#,
        ] {
            let value = other.encode_utf16().chain([0]).collect::<Vec<_>>();
            assert_eq!(
                classify(path, &value).unwrap_err().kind(),
                io::ErrorKind::AlreadyExists
            );
        }
    }
}
