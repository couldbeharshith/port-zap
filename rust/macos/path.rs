use std::{ffi::CString, io, mem::MaybeUninit, os::unix::ffi::OsStrExt, path::Path};

pub(super) fn require_local_mount(path: &Path) -> io::Result<()> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    let mut mount = MaybeUninit::<libc::statfs>::uninit();
    if unsafe { libc::statfs(path.as_ptr(), mount.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if unsafe { mount.assume_init() }.f_flags & libc::MNT_LOCAL as u32 == 0 {
        return Err(io::Error::other("non-local project path"));
    }
    Ok(())
}
