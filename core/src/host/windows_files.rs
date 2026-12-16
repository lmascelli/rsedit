//! Operations on the directory entry itself, including dangling links.
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use std::path::Path;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_READONLY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FileBasicInfo, FileIdInfo, GetFileInformationByHandleEx,
    MoveFileExW, SetFileAttributesW,
};

fn open(path: &Path, share: u32) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(share)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

fn basic(file: &File) -> io::Result<FILE_BASIC_INFO> {
    let mut info = FILE_BASIC_INFO::default();
    // SAFETY: the live handle and output buffer match FileBasicInfo.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileBasicInfo,
            (&raw mut info).cast(),
            size_of_val(&info) as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(info)
}

/// Use the full 128-bit file ID, including on ReFS. Access time changes
/// on reads and is deliberately absent from the version.
pub(super) fn identity(path: &Path) -> io::Result<(String, String)> {
    let file = open(path, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)?;
    let mut info = FILE_ID_INFO::default();
    // SAFETY: the live handle and output buffer match FileIdInfo.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&raw mut info).cast(),
            size_of_val(&info) as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let index = u128::from_le_bytes(info.FileId.Identifier);
    if index == 0 {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let id = format!("{:x}:{index:x}", info.VolumeSerialNumber);
    let b = basic(&file)?;
    let version = format!(
        "{id}:{}:{}:{}:{}:{}",
        b.CreationTime,
        b.ChangeTime,
        b.LastWriteTime,
        b.FileAttributes,
        file.metadata()?.len()
    );
    Ok((id, version))
}

fn wide(path: &str) -> io::Result<Vec<u16>> {
    if path.contains('\0') {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(path.encode_utf16().chain([0]).collect())
}

pub(super) fn rename_exclusive(from: &str, to: &str) -> io::Result<()> {
    let from = wide(from)?;
    let to = wide(to)?;
    // SAFETY: both UTF-16 paths are terminated and live through the call.
    // Zero flags forbid replacement and cross-volume copy/delete.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(crate) fn set_modes(path: &str, mode: u32) -> io::Result<()> {
    let readonly = match mode {
        0o444 => FILE_ATTRIBUTE_READONLY,
        0o666 => 0,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Windows supports only 0444 and 0666",
            ));
        }
    };
    // Hold the entry without sharing delete access during the path-based
    // update. Changing READONLY needs no write access to the file data.
    let file = open(Path::new(path), FILE_SHARE_READ | FILE_SHARE_WRITE)?;
    let old = basic(&file)?.FileAttributes;
    if old & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a regular file",
        ));
    }
    // NORMAL is valid only alone. Zero would leave the attributes unchanged.
    let flags = (old & !(FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_NORMAL)) | readonly;
    let flags = if flags == 0 {
        FILE_ATTRIBUTE_NORMAL
    } else {
        flags
    };
    let path = wide(path)?;
    // SAFETY: path is a live, NUL-terminated UTF-16 string.
    if unsafe { SetFileAttributesW(path.as_ptr(), flags) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
