//! Who a file belongs to: the numbers the file system has, and the names that
//! this machine's user and group databases give them.
//!
//! Design: `doc/architettura-editor.typ, <mod-dired>`.
use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_int};
use std::os::unix::fs::MetadataExt;
use std::ptr;
use std::sync::Arc;

/// The longest entry of a database that is read: a group carries the names
/// of all its members.
const LONGEST_ENTRY: usize = 1 << 20;

/// The user and the group of a file. A number nobody has, such as that of a
/// user since deleted, has no name.
pub(crate) struct Owner {
    pub uid: u32,
    pub gid: u32,
    pub user: Option<Arc<str>>,
    pub group: Option<Arc<str>>,
}

/// The names found so far. One is kept for one listing, whose many files have
/// few owners: a database can be on the network, and can change.
#[derive(Default)]
pub(super) struct Names {
    users: HashMap<u32, Option<Arc<str>>>,
    groups: HashMap<u32, Option<Arc<str>>>,
}

impl Names {
    /// Returns the owner that META, a file's, has.
    pub fn owner(&mut self, meta: &std::fs::Metadata) -> Owner {
        let (uid, gid) = (meta.uid(), meta.gid());
        let user = self.users.entry(uid).or_insert_with(|| user_name(uid));
        let group = self.groups.entry(gid).or_insert_with(|| group_name(gid));
        Owner {
            uid,
            gid,
            user: user.clone(),
            group: group.clone(),
        }
    }
}

fn user_name(uid: u32) -> Option<Arc<str>> {
    name(|buffer| {
        // SAFETY: a `passwd` is integers and pointers, all of which may be zero.
        let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
        let mut found = ptr::null_mut();
        // SAFETY: each pointer is to a live value of the right type, and the
        // length is the buffer's.
        let status = unsafe {
            libc::getpwuid_r(
                uid,
                &mut entry,
                buffer.as_mut_ptr(),
                buffer.len(),
                &mut found,
            )
        };
        (status, (!found.is_null()).then_some(entry.pw_name))
    })
}

fn group_name(gid: u32) -> Option<Arc<str>> {
    name(|buffer| {
        // SAFETY: a `group` is integers and pointers, all of which may be zero.
        let mut entry: libc::group = unsafe { std::mem::zeroed() };
        let mut found = ptr::null_mut();
        // SAFETY: as in `user_name`.
        let status = unsafe {
            libc::getgrgid_r(
                gid,
                &mut entry,
                buffer.as_mut_ptr(),
                buffer.len(),
                &mut found,
            )
        };
        (status, (!found.is_null()).then_some(entry.gr_name))
    })
}

/// Returns the name that ASK finds in a database, given a buffer for the
/// entry: its answer is the status of the call and, when there is an entry, a
/// pointer into the buffer. `None` also for a name that is not UTF-8, or that
/// would break the line it is shown on.
fn name(ask: impl Fn(&mut [c_char]) -> (c_int, Option<*mut c_char>)) -> Option<Arc<str>> {
    let mut buffer = vec![0; 1024];
    loop {
        match ask(&mut buffer) {
            (libc::ERANGE, _) if buffer.len() < LONGEST_ENTRY => {
                buffer.resize(buffer.len() * 2, 0);
            }
            (0, Some(name)) if !name.is_null() => {
                // SAFETY: the call succeeded, so this is a C string in
                // `buffer`, which is alive and not written again.
                let name = unsafe { CStr::from_ptr(name) }.to_str().ok()?;
                let shown = !name.is_empty() && !name.contains(char::is_control);
                return shown.then(|| name.into());
            }
            _ => return None,
        }
    }
}
