use std::path::Path;

pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const VALUE_NAME: &str = "DzsSpeedy";

#[cfg(windows)]
pub fn is_enabled() -> Result<bool, String> {
    use windows::core::w;
    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};

    let mut buffer = [0u16; 1024];
    let mut byte_len = (buffer.len() * std::mem::size_of::<u16>()) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Run"),
            w!("DzsSpeedy"),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut byte_len),
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(false);
    }
    if status.is_err() {
        return Err(format!("registry read failed: {status:?}"));
    }
    let units = (byte_len as usize / std::mem::size_of::<u16>()).min(buffer.len());
    let end = buffer[..units]
        .iter()
        .position(|value| *value == 0)
        .unwrap_or(units);
    Ok(end > 0)
}

#[cfg(windows)]
pub fn set_enabled(enabled: bool, executable: &Path) -> Result<(), String> {
    use windows::core::w;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        RegDeleteValueW, RegSetValueExW, HKEY_CURRENT_USER, REG_SZ,
    };

    if !enabled {
        let status = unsafe { RegDeleteValueW(HKEY_CURRENT_USER, w!("DzsSpeedy")) };
        if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        return Err(format!("registry delete failed: {status:?}"));
    }

    let value = executable.to_string_lossy();
    let wide = value
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect::<Vec<u16>>();
    let bytes = unsafe {
        std::slice::from_raw_parts(
            wide.as_ptr().cast::<u8>(),
            wide.len() * std::mem::size_of::<u16>(),
        )
    };
    let status =
        unsafe { RegSetValueExW(HKEY_CURRENT_USER, w!("DzsSpeedy"), 0, REG_SZ, Some(bytes)) };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("registry write failed: {status:?}"))
    }
}

#[cfg(not(windows))]
pub fn is_enabled() -> Result<bool, String> {
    Ok(false)
}

#[cfg(not(windows))]
pub fn set_enabled(_enabled: bool, _executable: &Path) -> Result<(), String> {
    Err("Windows autostart is unavailable on this platform".into())
}
