use std::path::Path;

pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const VALUE_NAME: &str = "DzsSpeedy";

pub fn format_run_value(executable: &Path) -> String {
    format!("\"{}\"", executable.display())
}

#[cfg(windows)]
fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
pub fn is_enabled() -> Result<bool, String> {
    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};

    let subkey = to_wide(RUN_KEY);
    let value_name = to_wide(VALUE_NAME);
    let mut buffer = [0u16; 1024];
    let mut byte_len = (buffer.len() * std::mem::size_of::<u16>()) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            windows::core::PCWSTR(subkey.as_ptr()),
            windows::core::PCWSTR(value_name.as_ptr()),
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
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegSetValueExW, HKEY_CURRENT_USER, HKEY,
        KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    let subkey = to_wide(RUN_KEY);
    let value_name = to_wide(VALUE_NAME);
    let mut handle = HKEY::default();
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut handle,
            None,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(format!("open Run key failed: {status:?}"));
    }

    let result = (|| {
        if !enabled {
            let status = unsafe { RegDeleteValueW(handle, PCWSTR(value_name.as_ptr())) };
            if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
                return Ok(());
            }
            return Err(format!("registry delete failed: {status:?}"));
        }

        let wide = to_wide(&format_run_value(executable));
        let bytes = unsafe {
            std::slice::from_raw_parts(
                wide.as_ptr().cast::<u8>(),
                wide.len() * std::mem::size_of::<u16>(),
            )
        };
        let status = unsafe {
            RegSetValueExW(
                handle,
                PCWSTR(value_name.as_ptr()),
                0,
                REG_SZ,
                Some(bytes),
            )
        };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("registry write failed: {status:?}"))
        }
    })();

    unsafe {
        let _ = RegCloseKey(handle);
    }
    result
}

#[cfg(not(windows))]
pub fn is_enabled() -> Result<bool, String> {
    Ok(false)
}

#[cfg(not(windows))]
pub fn set_enabled(_enabled: bool, _executable: &Path) -> Result<(), String> {
    Err("Windows autostart is unavailable on this platform".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_key_and_value_name_match_windows_autostart_contract() {
        assert_eq!(RUN_KEY, r"Software\Microsoft\Windows\CurrentVersion\Run");
        assert_eq!(VALUE_NAME, "DzsSpeedy");
    }

    #[test]
    fn run_command_value_quotes_paths_with_spaces() {
        assert_eq!(
            format_run_value(Path::new(r"C:\Program Files (x86)\DzsSpeedy\DzsSpeedy.exe")),
            r#""C:\Program Files (x86)\DzsSpeedy\DzsSpeedy.exe""#
        );
        assert_eq!(
            format_run_value(Path::new(r"C:\Apps\DzsSpeedy.exe")),
            r#""C:\Apps\DzsSpeedy.exe""#
        );
    }
}
