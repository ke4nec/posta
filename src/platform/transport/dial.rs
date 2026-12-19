use crate::outbox::{Error, Result};
use std::{
    mem::zeroed,
    net::TcpStream,
    os::windows::io::{AsRawHandle, FromRawHandle, FromRawSocket, OwnedHandle},
    ptr::{null, null_mut},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};
use windows_sys::Win32::{
    Foundation::WAIT_OBJECT_0,
    Networking::WinSock::*,
    System::{
        IO::OVERLAPPED,
        Threading::{
            CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
        },
    },
};

fn event() -> Result<OwnedHandle> {
    // SAFETY: unnamed manual-reset event, initially unsignalled, owned by the caller.
    let raw = unsafe { CreateEventW(null(), 1, 0, null()) };
    if raw.is_null() {
        return Err(Error::Network);
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

// The connected MailSocket retains this token until after its TcpStream is closed.
struct DialSignal(OwnedHandle);

impl DialSignal {
    fn new() -> Result<Self> {
        let signal = event()?;
        // SAFETY: Winsock fills WSADATA synchronously. Drop balances this reference.
        if unsafe { WSAStartup(0x0202, &mut zeroed()) } != 0 {
            return Err(Error::Network);
        }
        Ok(Self(signal))
    }
}

impl Drop for DialSignal {
    fn drop(&mut self) {
        unsafe { WSACleanup() };
    }
}

#[derive(Default)]
pub struct DialCancel {
    cancelled: AtomicBool,
    signal: OnceLock<Result<DialSignal>>,
}

impl DialCancel {
    fn handle(&self) -> Result<&OwnedHandle> {
        match self.signal.get_or_init(DialSignal::new) {
            Ok(signal) => Ok(&signal.0),
            Err(error) => Err(*error),
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        if let Some(Ok(signal)) = self.signal.get() {
            // SAFETY: the event is shared for the lifetime of this download.
            unsafe { SetEvent(signal.0.as_raw_handle()) };
        }
    }
}

fn wait(done: &OwnedHandle, cancel: &OwnedHandle, timeout: u32) -> Result<()> {
    // Prefer a completed operation if cancellation raced with its result.
    let handles = [done.as_raw_handle(), cancel.as_raw_handle()];
    // SAFETY: both handles are live for the entire wait.
    match unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, timeout) } {
        WAIT_OBJECT_0 => Ok(()),
        1 => Err(Error::Canceled),
        _ => Err(Error::Network),
    }
}

struct Addresses(*mut ADDRINFOEXW);

impl Drop for Addresses {
    fn drop(&mut self) {
        // SAFETY: a successful GetAddrInfoExW transfers the list to this owner.
        unsafe { FreeAddrInfoExW(self.0) };
    }
}

fn resolve(host: &str, port: u16, cancel: &OwnedHandle) -> Result<Addresses> {
    let host: Vec<_> = host.encode_utf16().chain([0]).collect();
    let port: Vec<_> = port.to_string().encode_utf16().chain([0]).collect();
    let done = event()?;
    // SAFETY: all inputs, outputs and OVERLAPPED stay in scope until the completion event,
    // including when GetAddrInfoExCancel races with an already completed lookup.
    unsafe {
        let mut request: OVERLAPPED = zeroed();
        request.hEvent = done.as_raw_handle();
        let mut hints: ADDRINFOEXW = zeroed();
        hints.ai_socktype = SOCK_STREAM;
        hints.ai_protocol = IPPROTO_TCP;
        let mut addresses = null_mut();
        let mut query = null_mut();
        let mut status = GetAddrInfoExW(
            host.as_ptr(),
            port.as_ptr(),
            NS_ALL,
            null(),
            &hints,
            &raw mut addresses,
            null(),
            &raw mut request,
            None,
            &mut query,
        );
        if status == WSA_IO_PENDING {
            if wait(&done, cancel, INFINITE).is_err() {
                GetAddrInfoExCancel(&query);
                WaitForSingleObject(done.as_raw_handle(), INFINITE);
            }
            status = GetAddrInfoExOverlappedResult(&request);
        }
        match status {
            0 => Ok(Addresses(addresses)),
            WSA_E_CANCELLED | WSAECANCELLED => Err(Error::Canceled),
            _ => Err(Error::Network),
        }
    }
}

pub(super) fn tcp(host: &str, port: u16, cancel: &DialCancel) -> Result<TcpStream> {
    let signal = cancel.handle()?;
    // Cancellation may have arrived before the worker created the event.
    if cancel.is_cancelled() {
        return Err(Error::Canceled);
    }
    let addresses = resolve(host, port, signal)?;
    let mut next = addresses.0;
    // SAFETY: the address list owns every node and sockaddr until the loop exits.
    while let Some(address) = unsafe { next.as_ref() } {
        if cancel.is_cancelled() {
            return Err(Error::Canceled);
        }
        match connect_one(address, signal) {
            Err(Error::Network) => next = address.ai_next,
            result => return result,
        }
    }
    Err(Error::Network)
}

fn connect_one(address: &ADDRINFOEXW, cancel: &OwnedHandle) -> Result<TcpStream> {
    let done = event()?;
    let event = done.as_raw_handle() as WSAEVENT;
    // SAFETY: the socket is transferred to TcpStream exactly once. It closes before
    // the event on every failed attempt, including cancellation and timeout.
    unsafe {
        let raw = WSASocketW(
            address.ai_family,
            SOCK_STREAM,
            IPPROTO_TCP,
            null(),
            0,
            WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT,
        );
        if raw == INVALID_SOCKET {
            return Err(Error::Network);
        }
        let stream = TcpStream::from_raw_socket(raw as _);
        if WSAEventSelect(raw, event, FD_CONNECT as i32) != 0 {
            return Err(Error::Network);
        }
        if connect(raw, address.ai_addr, address.ai_addrlen as i32) == SOCKET_ERROR {
            if WSAGetLastError() != WSAEWOULDBLOCK {
                return Err(Error::Network);
            }
            wait(&done, cancel, 12_000)?;
            let mut events: WSANETWORKEVENTS = zeroed();
            if WSAEnumNetworkEvents(raw, event, &mut events) != 0
                || events.iErrorCode[FD_CONNECT_BIT as usize] != 0
            {
                return Err(Error::Network);
            }
        }
        // WSAEventSelect makes the socket nonblocking. Disassociate before restoring blocking I/O.
        if WSAEventSelect(raw, 0, 0) != 0 {
            return Err(Error::Network);
        }
        stream.set_nonblocking(false)?;
        Ok(stream)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_wakes_pending_waits_and_preserves_completed_events() {
        let done = event().unwrap();
        let cancel = DialCancel::default();
        let signal = cancel.handle().unwrap();
        std::thread::scope(|scope| {
            let pending = scope.spawn(|| wait(&done, signal, 12_000));
            cancel.cancel();
            assert_eq!(pending.join().unwrap(), Err(Error::Canceled));
        });
        // A completed connect can report a real failure even if cancellation also fired.
        unsafe { SetEvent(done.as_raw_handle()) };
        assert_eq!(wait(&done, signal, 0), Ok(()));
        let early = DialCancel::default();
        early.cancel();
        assert_eq!(tcp("localhost", 993, &early).unwrap_err(), Error::Canceled);
    }
}
