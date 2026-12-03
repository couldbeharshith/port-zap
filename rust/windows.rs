use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{Diagnostics::ToolHelp::*, Services::*, Threading::*},
};

fn checked(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
fn open(pid: u32, rights: u32) -> io::Result<OwnedHandle> {
    let handle = unsafe { OpenProcess(rights, 0, pid) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}
// A limited query handle is sufficient to label ordinary endpoint owners.
pub fn image_stem(pid: u32) -> Option<String> {
    let handle = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let mut path = [0u16; 512];
    let mut len = path.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(handle.as_raw_handle(), 0, path.as_mut_ptr(), &mut len)
    };
    if ok == 0 {
        return None;
    }
    let name = path[..len as usize]
        .rsplit(|&c| c == u16::from(b'\\'))
        .next()?;
    let lower = String::from_utf16(name).ok()?.to_lowercase();
    Some(lower.strip_suffix(".exe").unwrap_or(&lower).to_owned())
}

fn creation(handle: HANDLE) -> io::Result<u64> {
    let mut dates = [FILETIME::default(); 4];
    unsafe {
        checked(GetProcessTimes(
            handle,
            &mut dates[0],
            &mut dates[1],
            &mut dates[2],
            &mut dates[3],
        ))?;
    }
    Ok((u64::from(dates[0].dwHighDateTime) << 32) | u64::from(dates[0].dwLowDateTime))
}
pub fn birth(pid: u32) -> io::Result<u64> {
    creation(open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?.as_raw_handle())
}
pub struct Pinned(OwnedHandle);
impl Pinned {
    pub fn new(pid: u32, expected: Option<u64>) -> io::Result<Self> {
        let handle = open(
            pid,
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE,
        )?;
        if expected != Some(creation(handle.as_raw_handle())?) {
            return Err(io::Error::other("process identity changed"));
        }
        let pinned = Self(handle);
        pinned.check()?;
        Ok(pinned)
    }
    pub fn check(&self) -> io::Result<()> {
        let handle = self.0.as_raw_handle();
        if unsafe { WaitForSingleObject(handle, 0) } != WAIT_TIMEOUT {
            return Err(io::Error::other("process exited or could not be verified"));
        }
        let mut critical = 0;
        unsafe {
            checked(IsProcessCritical(handle, &mut critical))?;
        }
        if critical != 0 {
            return Err(io::Error::other("critical Windows process"));
        }
        Ok(())
    }
    pub fn stop(&self) -> io::Result<()> {
        self.check()?;
        unsafe {
            checked(TerminateProcess(self.0.as_raw_handle(), 1))?;
        }
        if unsafe { WaitForSingleObject(self.0.as_raw_handle(), 3000) } != WAIT_OBJECT_0 {
            return Err(io::Error::other("termination could not be confirmed"));
        }
        Ok(())
    }
}
pub fn parents() -> io::Result<BTreeMap<u32, u32>> {
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let snap = unsafe { OwnedHandle::from_raw_handle(snap) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    unsafe {
        checked(Process32FirstW(snap.as_raw_handle(), &mut entry))?;
    }
    let mut rows = BTreeMap::new();
    loop {
        rows.insert(entry.th32ProcessID, entry.th32ParentProcessID);
        if unsafe { Process32NextW(snap.as_raw_handle(), &mut entry) } == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_NO_MORE_FILES as i32) {
                return Err(error);
            }
            return Ok(rows);
        }
    }
}
pub fn services() -> io::Result<BTreeSet<u32>> {
    struct Manager(SC_HANDLE);
    impl Drop for Manager {
        fn drop(&mut self) {
            unsafe {
                CloseServiceHandle(self.0);
            }
        }
    }
    let handle = unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_ENUMERATE_SERVICE) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let manager = Manager(handle);
    // A pointer-aligned buffer holds both status entries and their name strings.
    let mut buffer = vec![0usize; 256 * 1024 / size_of::<usize>()];
    let mut pids = BTreeSet::new();
    let mut resume = 0;
    loop {
        let mut count = 0;
        let mut needed = 0;
        let ok = unsafe {
            EnumServicesStatusExW(
                manager.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_ACTIVE,
                buffer.as_mut_ptr().cast(),
                size_of_val(buffer.as_slice()) as u32,
                &mut needed,
                &mut count,
                &mut resume,
                null_mut(),
            )
        };
        if ok == 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(ERROR_MORE_DATA as i32) || count == 0 {
                return Err(err);
            }
        }
        if count as usize
            > size_of_val(buffer.as_slice()) / size_of::<ENUM_SERVICE_STATUS_PROCESSW>()
        {
            return Err(io::Error::other("invalid service enumeration"));
        }
        let entries = unsafe {
            std::slice::from_raw_parts(
                buffer.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
                count as usize,
            )
        };
        pids.extend(entries.iter().map(|e| e.ServiceStatusProcess.dwProcessId));
        if ok != 0 {
            return Ok(pids);
        }
    }
}

pub fn set_exclusive(socket: &socket2::Socket) -> io::Result<()> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{
        SO_EXCLUSIVEADDRUSE, SOL_SOCKET, WSAGetLastError, setsockopt,
    };
    let enabled = 1i32;
    // Winsock copies this DWORD while the borrowed socket is live.
    let status = unsafe {
        setsockopt(
            socket.as_raw_socket() as usize,
            SOL_SOCKET,
            SO_EXCLUSIVEADDRUSE,
            (&raw const enabled).cast(),
            size_of_val(&enabled) as i32,
        )
    };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
    }
    Ok(())
}

pub fn interactive_input() -> bool {
    use windows_sys::Win32::System::Console::GetConsoleMode;
    let mut mode = 0;
    unsafe { GetConsoleMode(io::stdin().as_raw_handle(), &mut mode) != 0 }
}
