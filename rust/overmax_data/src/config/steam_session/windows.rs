use std::path::Path;

use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use winreg::RegKey;

/// Steam이 적어 둔 위치가 먼저다. 정해진 폴더에는 옮기기 전의 옛 설치가 남아 있을 수 있다.
pub(super) fn find_steam_path() -> Option<String> {
    let registry = [
        (HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath"),
        (HKEY_LOCAL_MACHINE, r"Software\Valve\Steam", "InstallPath"),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\Wow6432Node\Valve\Steam",
            "InstallPath",
        ),
    ]
    .into_iter()
    .filter_map(|(root, key, value)| {
        let key = RegKey::predef(root).open_subkey(key).ok()?;
        key.get_value::<String, _>(value).ok()
    });
    let fixed = [r"C:\Program Files (x86)\Steam", r"C:\Program Files\Steam"].map(String::from);
    registry
        .chain(fixed)
        .chain(std::iter::once_with(find_steam_from_processes).flatten())
        .find(|path| Path::new(path).join("config/loginusers.vdf").exists())
}

fn find_steam_from_processes() -> Option<String> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }

        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let exe_name = OsString::from_wide(&entry.szExeFile[..len]);
                if exe_name.to_string_lossy().eq_ignore_ascii_case("steam.exe") {
                    let pid = entry.th32ProcessID;
                    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                    if !handle.is_null() {
                        let mut buffer = [0u16; 4096];
                        let mut size = buffer.len() as u32;
                        if QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut size)
                            != 0
                        {
                            CloseHandle(handle);
                            CloseHandle(snapshot);
                            let full_path = OsString::from_wide(&buffer[..size as usize]);
                            let path = PathBuf::from(full_path);
                            if let Some(parent) = path.parent() {
                                return Some(parent.to_string_lossy().into_owned());
                            }
                            return None;
                        }
                        CloseHandle(handle);
                    }
                }

                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
    }
    None
}
