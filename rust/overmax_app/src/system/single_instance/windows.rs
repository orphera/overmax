//! Named mutex so only one Overmax process runs.

use std::ptr::null;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, HANDLE,
};
use windows_sys::Win32::System::Threading::CreateMutexW;

use super::Refusal;

const MUTEX_NAME: &str = "OvermaxSingleInstanceMutex";

#[derive(Debug)]
pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl SingleInstanceGuard {
    pub(super) fn try_acquire() -> Result<Self, Refusal> {
        Self::try_acquire_named(MUTEX_NAME)
    }

    fn try_acquire_named(name: &str) -> Result<Self, Refusal> {
        let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        // SAFETY: `name`은 0으로 끝나고 호출이 끝날 때까지 살아 있다.
        let (handle, error) = unsafe {
            let handle = CreateMutexW(null(), 0, name.as_ptr());
            (handle, GetLastError())
        };
        // 실패하면 핸들이 없고, 이미 있으면 그것의 핸들이 온다. 핸들은 어느 쪽이든 닫는다.
        let guard = (!handle.is_null()).then(|| Self { handle });
        match (guard, error) {
            // 관리자 권한으로 실행 중인 Overmax의 이름은 여는 것부터 거절된다.
            (_, ERROR_ALREADY_EXISTS | ERROR_ACCESS_DENIED) => Err(Refusal::AlreadyRunning),
            (Some(guard), _) => Ok(guard),
            (None, error) => Err(Refusal::Failed(
                std::io::Error::from_raw_os_error(error as i32).to_string(),
            )),
        }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        // SAFETY: 이 핸들은 `CreateMutexW`가 준 것이고 여기서만 닫는다.
        unsafe {
            CloseHandle(self.handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;

    fn test_name(what: &str) -> String {
        format!("OvermaxSingleInstanceTest-{what}-{}", std::process::id())
    }

    #[test]
    fn only_one_at_a_time() {
        let name = test_name("one");
        let first = SingleInstanceGuard::try_acquire_named(&name).unwrap();
        let second = SingleInstanceGuard::try_acquire_named(&name);
        assert!(matches!(second, Err(Refusal::AlreadyRunning)));
        drop(first);
        assert!(SingleInstanceGuard::try_acquire_named(&name).is_ok());
    }

    #[test]
    fn a_program_with_more_rights_counts_as_running() {
        let name = test_name("rights");
        let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        // 관리자 권한으로 만든 것처럼 읽기만 허락한다.
        let handle = unsafe {
            let mut descriptor = std::ptr::null_mut();
            let read_only = wide("D:(A;;GRGX;;;WD)");
            let made = ConvertStringSecurityDescriptorToSecurityDescriptorW(
                read_only.as_ptr(),
                1,
                &mut descriptor,
                std::ptr::null_mut(),
            );
            assert_ne!(made, 0);
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            };
            CreateMutexW(&attributes, 0, wide(&name).as_ptr())
        };
        assert!(!handle.is_null());
        let _other = SingleInstanceGuard { handle };

        let refused = SingleInstanceGuard::try_acquire_named(&name);
        assert!(matches!(refused, Err(Refusal::AlreadyRunning)));
    }
}
