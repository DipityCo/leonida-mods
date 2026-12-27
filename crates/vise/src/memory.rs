//! Checked reads of this process's memory, for looking at game code and data
//! without faulting: the system is asked first whether the bytes are there to
//! read (`VirtualQuery` on Windows, `/proc/self/maps` on Linux). Other systems,
//! which the game does not run on, have nothing readable.
//!
//! These are for addresses found by research, which may be anything, and cost
//! a system call or more each; on Linux every check reads the whole memory
//! map. The game's lists that a native answered or a hook was given need none
//! of it: see [`rage`](crate::rage).
//!
//! A check is only as good as the moment it was made: memory the game frees
//! on another thread between the check and the copy can still fault. Read
//! game data from the script thread (a tick or a native-handler detour),
//! where script heap objects stay put.

/// Addresses below this are never valid in a Windows process, and are not
/// used by the game on Linux either.
pub(crate) const LOWEST: u64 = 0x10000;

/// How many bytes from `addr` (up to `want`) lie in mapped, readable memory
/// (on Windows: committed pages that are no guard pages).
#[must_use]
pub fn readable_len(addr: usize, want: usize) -> usize {
    imp::accessible_len(addr, want, Access::Read)
}

/// As [`readable_len`], for memory that is also writable in place.
#[must_use]
pub fn writable_len(addr: usize, want: usize) -> usize {
    imp::accessible_len(addr, want, Access::Write)
}

/// What memory must allow to count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
enum Access {
    Read,
    Write,
}

/// Copies `len` bytes at `address` if all of them are readable.
///
/// # Safety
/// While this runs, nothing may free or write these bytes: no other thread,
/// and no `&mut` to them may be live. The check is no help against that (see
/// the [module docs](self)). An address that is not mapped is fine.
#[must_use]
pub unsafe fn read_bytes(address: u64, len: usize) -> Option<Vec<u8>> {
    let addr = usize::try_from(address).ok()?;
    if address < LOWEST || readable_len(addr, len) < len {
        return None;
    }
    let mut out = vec![0u8; len];
    // SAFETY: `readable_len` confirmed these bytes are mapped and readable;
    // that they stay so and unchanged is the caller's contract.
    unsafe { std::ptr::copy_nonoverlapping(addr as *const u8, out.as_mut_ptr(), len) };
    Some(out)
}

/// Reads the 8-byte-aligned `u64` at `address`, if it is readable.
///
/// # Safety
/// As for [`read_bytes`].
#[must_use]
pub unsafe fn read_u64(address: u64) -> Option<u64> {
    let addr = usize::try_from(address).ok()?;
    if address < LOWEST || addr % 8 != 0 || readable_len(addr, 8) < 8 {
        return None;
    }
    // SAFETY: `readable_len` confirmed these 8 aligned bytes are mapped and
    // readable; that they stay so is the caller's contract.
    Some(unsafe { std::ptr::read(addr as *const u64) })
}

#[cfg(windows)]
mod imp {
    use super::Access;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE,
        PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE,
        PAGE_WRITECOPY, VirtualQuery,
    };

    pub fn accessible_len(addr: usize, want: usize, access: Access) -> usize {
        let allowed = match access {
            Access::Read => {
                PAGE_READONLY
                    | PAGE_READWRITE
                    | PAGE_WRITECOPY
                    | PAGE_EXECUTE_READ
                    | PAGE_EXECUTE_READWRITE
                    | PAGE_EXECUTE_WRITECOPY
            }
            Access::Write => PAGE_READWRITE | PAGE_EXECUTE_READWRITE,
        };
        let mut done = 0usize;
        while done < want {
            // SAFETY: all-zero is a valid MEMORY_BASIC_INFORMATION.
            let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: VirtualQuery only inspects the address space; `info` is
            // a valid out-buffer of the size passed.
            let n = unsafe {
                VirtualQuery(
                    (addr + done) as *const _,
                    &mut info,
                    size_of::<MEMORY_BASIC_INFORMATION>(),
                )
            };
            if n == 0
                || info.State != MEM_COMMIT
                || info.Protect & (PAGE_GUARD | PAGE_NOACCESS) != 0
                || info.Protect & allowed == 0
            {
                break;
            }
            let region_end = info.BaseAddress as usize + info.RegionSize;
            done = (region_end - addr).min(want);
        }
        done
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::Access;

    pub fn accessible_len(addr: usize, want: usize, access: Access) -> usize {
        // As bytes: the paths in it need not be UTF-8.
        let maps = std::fs::read("/proc/self/maps").unwrap_or_default();
        super::mapped_len(&maps, addr, want, access)
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    use super::Access;

    pub fn accessible_len(_addr: usize, _want: usize, _access: Access) -> usize {
        0
    }
}

/// How many bytes from `addr` (up to `want`) `maps` has mapped with `access`.
/// `maps` is a `/proc/<pid>/maps`: a line for each mapping, by address,
/// `7f1c40000000-7f1c40021000 rw-p 00000000 00:00 0 [path]`.
#[cfg(any(target_os = "linux", test))]
fn mapped_len(maps: &[u8], addr: usize, want: usize, access: Access) -> usize {
    let Some(end) = addr.checked_add(want) else {
        return 0;
    };
    let mut at = addr;
    for line in maps.split(|&b| b == b'\n') {
        let Some((from, to, allowed)) = mapping(line) else {
            continue;
        };
        if to <= at {
            continue;
        }
        let writable = access == Access::Read || allowed[1] == b'w';
        if from > at || at >= end || allowed[0] != b'r' || !writable {
            break;
        }
        at = to;
    }
    at.min(end) - addr
}

/// A line's start, end and permissions (`rwxp`).
#[cfg(any(target_os = "linux", test))]
fn mapping(line: &[u8]) -> Option<(usize, usize, &[u8])> {
    let mut words = line.split(|&b| b == b' ');
    let range = std::str::from_utf8(words.next()?).ok()?;
    let (from, to) = range.split_once('-')?;
    let allowed = words.next().filter(|p| p.len() == 4)?;
    Some((
        usize::from_str_radix(from, 16).ok()?,
        usize::from_str_radix(to, 16).ok()?,
        allowed,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAPS: &[u8] = b"\
00400000-00452000 r-xp 00000000 08:02 173521 /usr/bin/d\xFFb us
00651000-00652000 r--p 00051000 08:02 173521 /usr/bin/dbus
00652000-00655000 rw-p 00052000 08:02 173521 /usr/bin/dbus
00655000-00656000 ---p 00000000 00:00 0
00656000-00657000 rw-p 00000000 00:00 0
not a mapping
7fff0000-7fff1000 -w-p 00000000 00:00 0
";

    #[test]
    fn finds_mapped_memory() {
        let read = |addr, want| mapped_len(MAPS, addr, want, Access::Read);
        let write = |addr, want| mapped_len(MAPS, addr, want, Access::Write);
        assert_eq!(read(0x40_0000, 0x10), 0x10);
        assert_eq!(read(0x45_1FF8, 0x10), 8, "up to the gap");
        assert_eq!(read(0x3F_FFF8, 0x10), 0, "starts before it");
        assert_eq!(read(0x45_2000, 1), 0, "ends are not inside");
        assert_eq!(read(0x65_1000, 0x4000), 0x4000, "over two mappings");
        assert_eq!(read(0x65_1000, 0x9000), 0x4000, "up to the guard page");
        assert_eq!(read(0x65_5000, 1), 0);
        assert_eq!(write(0x65_1000, 0x10), 0);
        assert_eq!(write(0x65_2FF0, 0x4000), 0x2010);
        assert_eq!((read(0x7FFF_0000, 1), write(0x7FFF_0000, 1)), (0, 0));
        assert_eq!(read(0x40_0000, 0), 0);
        assert_eq!(read(usize::MAX, 2), 0, "past the end of memory");
        assert_eq!(mapped_len(b"", 0x40_0000, 1, Access::Read), 0);
    }

    #[test]
    fn reads_only_what_is_there() {
        let value = Box::new([0x1122_3344_5566_7788u64, 9]);
        let address = value.as_ptr() as u64;
        let known = cfg!(any(windows, target_os = "linux"));
        // SAFETY: a live local, and addresses nothing is at.
        unsafe {
            assert_eq!(read_u64(address), known.then_some(value[0]));
            let bytes = read_bytes(address + 8, 8);
            assert_eq!(bytes, known.then(|| 9u64.to_le_bytes().to_vec()));
            assert_eq!(read_u64(address + 1), None, "not aligned");
            assert_eq!((read_u64(0), read_u64(8)), (None, None));
            assert_eq!(read_bytes(u64::MAX - 4, 8), None);
        }
        let len = 16 * usize::from(known);
        assert_eq!(writable_len(address as usize, 16), len);
        // Constants are not writable, nor is code.
        static CONSTANT: [u64; 2] = [1, 2];
        assert_eq!(readable_len(CONSTANT.as_ptr() as usize, 16), len);
        assert_eq!(writable_len(CONSTANT.as_ptr() as usize, 16), 0);
    }
}
