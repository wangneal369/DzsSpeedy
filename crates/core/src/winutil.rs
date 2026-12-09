use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

pub fn to_wide(text: &str) -> Vec<u16> {
    OsStr::new(text).encode_wide().chain(std::iter::once(0)).collect()
}

