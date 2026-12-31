//! Resolve the Store package registered for this user without scanning WindowsApps.
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, ptr::null_mut};
use windows_sys::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetPackagesByPackageFamily(
        family: *const u16,
        count: *mut u32,
        names: *mut *mut u16,
        length: *mut u32,
        buffer: *mut u16,
    ) -> i32;
    fn GetPackagePathByFullName(name: *const u16, length: *mut u32, path: *mut u16) -> i32;
}

pub(super) fn installed() -> Option<PathBuf> {
    const FAMILY: &str = "OpenAI.Codex_2p2nqsd0c76g0";
    let family: Vec<_> = FAMILY.encode_utf16().chain([0]).collect();
    let (mut count, mut length) = (0, 0);
    // SAFETY: NUL-terminated package identity and the documented null sizing query.
    let status = unsafe {
        GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            null_mut(),
            &mut length,
            null_mut(),
        )
    };
    if status != ERROR_INSUFFICIENT_BUFFER as i32
        || !(1..=128).contains(&count)
        || !(1..=65536).contains(&length)
    {
        return None;
    }
    let mut names = vec![null_mut(); count as usize];
    let mut storage = vec![0u16; length as usize];
    // SAFETY: both out buffers have the reported capacities. A concurrent update
    // requiring more space returns an error and discovery falls back to PATH.
    let status = unsafe {
        GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            names.as_mut_ptr(),
            &mut length,
            storage.as_mut_ptr(),
        )
    };
    if status != 0 {
        return None;
    }
    names
        .into_iter()
        .take(count as usize)
        .filter_map(|name| {
            let offset = (name as usize).checked_sub(storage.as_ptr() as usize)? / 2;
            let name = storage.get(offset..)?;
            let end = name.iter().position(|c| *c == 0)?;
            let full = String::from_utf16(&name[..end]).ok()?;
            let version = full
                .strip_prefix("OpenAI.Codex_")?
                .strip_suffix("_x64__2p2nqsd0c76g0")?;
            let version: [u16; 4] = version
                .split('.')
                .map(str::parse)
                .collect::<Result<Vec<_>, _>>()
                .ok()?
                .try_into()
                .ok()?;
            let mut path = vec![0u16; 32768];
            let mut len = path.len() as u32;
            // SAFETY: name points into storage through its NUL terminator. len
            // matches the output buffer's length in UTF-16 code units.
            if unsafe { GetPackagePathByFullName(name.as_ptr(), &mut len, path.as_mut_ptr()) } != 0
            {
                return None;
            }
            let root = PathBuf::from(OsString::from_wide(
                &path[..path.iter().position(|c| *c == 0)?],
            ));
            let bin = root.join("app/resources/codex.exe");
            (bin.is_absolute() && bin.is_file()).then_some((version, bin))
        })
        .max_by_key(|(version, _)| *version)
        .map(|(_, bin)| bin)
}
