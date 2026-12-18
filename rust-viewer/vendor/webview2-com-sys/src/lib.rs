#[allow(
    non_snake_case,
    non_upper_case_globals,
    non_camel_case_types,
    dead_code,
    clippy::all
)]
pub mod Microsoft {
    pub mod Web {
        pub mod WebView2 {
            pub mod Win32 {
                mod windows_core {
                    macro_rules! link_webview2 {
                        ($library:literal $abi:literal fn $name:ident ( $($arg:ident : $ty:ty),* $(,)? ) -> $ret:ty) => (
                            #[inline]
                            #[allow(non_snake_case)]
                            unsafe fn $name($($arg: $ty),*) -> $ret {
                                static PROC: ::std::sync::OnceLock<usize> = ::std::sync::OnceLock::new();
                                let addr = *PROC.get_or_init(|| {
                                    crate::loader::resolve_proc_addr(
                                        concat!(stringify!($name), "\0").as_bytes(),
                                    )
                                });
                                if addr == 0 {
                                    return ::windows_core::HRESULT(-2147467259i32);
                                }
                                let f: unsafe extern $abi fn($($ty),*) -> $ret =
                                    ::core::mem::transmute(addr);
                                f($($arg),*)
                            }
                        )
                    }

                    pub(crate) use ::windows_core::*;
                    pub(crate) use link_webview2 as link;
                }

                include!("bindings.rs");
            }
        }
    }
}

mod loader {
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::sync::OnceLock;
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    static WEBVIEW2_LOADER_DLL: &[u8] = include_bytes!("../x64/WebView2Loader.dll");
    static MODULE_HANDLE: OnceLock<usize> = OnceLock::new();

    fn load_webview2_module() -> Option<HMODULE> {
        let raw = *MODULE_HANDLE.get_or_init(|| {
            if let Ok(hmod) = unsafe { LoadLibraryW(windows_core::w!("WebView2Loader.dll")) } {
                return hmod.0 as usize;
            }

            let base_dir = std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir)
                .join("OutlookPstViewer");
            let dll_path = base_dir.join("WebView2Loader.dll");

            let needs_write = match std::fs::metadata(&dll_path) {
                Ok(meta) => meta.len() != WEBVIEW2_LOADER_DLL.len() as u64,
                Err(_) => true,
            };
            if needs_write {
                let _ = std::fs::create_dir_all(&base_dir);
                let _ = std::fs::write(&dll_path, WEBVIEW2_LOADER_DLL);
            }

            let wide: Vec<u16> = dll_path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            if let Ok(hmod) = unsafe { LoadLibraryW(windows_core::PCWSTR(wide.as_ptr())) } {
                return hmod.0 as usize;
            }

            // Fallback to temp_dir if LOCALAPPDATA wasn't writable.
            let temp_dir = std::env::temp_dir().join("OutlookPstViewer");
            let temp_dll = temp_dir.join("WebView2Loader.dll");
            let _ = std::fs::create_dir_all(&temp_dir);
            let _ = std::fs::write(&temp_dll, WEBVIEW2_LOADER_DLL);
            let wide_tmp: Vec<u16> = temp_dll
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            unsafe { LoadLibraryW(windows_core::PCWSTR(wide_tmp.as_ptr())) }
                .map(|h| h.0 as usize)
                .unwrap_or(0)
        });

        if raw == 0 {
            None
        } else {
            Some(HMODULE(raw as *mut core::ffi::c_void))
        }
    }

    pub fn resolve_proc_addr(name_nul: &[u8]) -> usize {
        let Some(hmod) = load_webview2_module() else {
            return 0;
        };
        unsafe { GetProcAddress(hmod, windows_core::PCSTR(name_nul.as_ptr())) }
            .map(|f| f as usize)
            .unwrap_or(0)
    }
}

pub mod declared_interfaces;

#[cfg(test)]
mod test {
    use windows_core::w;

    use crate::Microsoft::Web::WebView2::Win32::*;

    #[test]
    fn compare_eq() {
        let mut result = 1;
        unsafe { CompareBrowserVersions(w!("1.0.0"), w!("1.0.0"), &mut result) }.unwrap();
        assert_eq!(0, result);
    }

    #[test]
    fn compare_lt() {
        let mut result = 0;
        unsafe { CompareBrowserVersions(w!("1.0.0"), w!("1.0.1"), &mut result) }.unwrap();
        assert_eq!(-1, result);
    }

    #[test]
    fn compare_gt() {
        let mut result = 0;
        unsafe { CompareBrowserVersions(w!("2.0.0"), w!("1.0.1"), &mut result) }.unwrap();
        assert_eq!(1, result);
    }
}
