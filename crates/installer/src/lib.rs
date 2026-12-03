//! Device enumerator and COM/FxProperties registry installer for New APO.
//! Requires Administrator privileges only when registering/attaching.

use shared::config::{APO_CLSID_STR, APO_MIC_CLSID_STR};
use std::path::Path;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, LUID};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::Security::Authorization::{
    SetEntriesInAclW, SetNamedSecurityInfoW, EXPLICIT_ACCESS_W, GRANT_ACCESS, SE_REGISTRY_KEY,
    TRUSTEE_IS_GROUP, TRUSTEE_IS_SID, TRUSTEE_W,
};
use windows::Win32::Security::{
    AdjustTokenPrivileges, AllocateAndInitializeSid, FreeSid, LookupPrivilegeValueW,
    DACL_SECURITY_INFORMATION, NO_INHERITANCE, OWNER_SECURITY_INFORMATION, PSID,
    SECURITY_NT_AUTHORITY, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
    TOKEN_QUERY,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_ALL_ACCESS, KEY_READ,
    KEY_WRITE, REG_DWORD, REG_MULTI_SZ, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

/// PKEY_Device_FriendlyName {a45c254e-df1c-4efd-8020-67d146a850e0}, 14
const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: windows::core::GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

/// PKEY_FX_StreamEffectClsid (SFX)
const PKEY_FX_SFX_CLSID: &str = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},5";
/// PKEY_SFX_ProcessingModes_Supported_For_Streaming (required on Windows 10/11)
const PKEY_SFX_MODES: &str = "{d3993a3f-99c2-4402-b5ec-a92a0367664b},5";
/// AUDIO_SIGNALPROCESSINGMODE_DEFAULT
const MODE_DEFAULT_GUID: &str = "{C18E2F7E-933D-4965-B7D1-1EEF228D2AF3}";
/// PKEY_AudioEndpoint_Disable_SysFx (0 = enhancements enabled)
const PKEY_DISABLE_SYSFX: &str = "{1da5d803-d492-4edd-8c23-e0c0ffee7f0e},5";

#[derive(Debug, Clone)]
pub struct AudioDevice {
    pub id: String,
    pub guid_only: String,
    pub name: String,
    pub is_capture: bool,
    pub apo_installed: bool,
}

fn check_apo_installed(guid_only: &str, is_capture: bool) -> bool {
    let flow = if is_capture { "Capture" } else { "Render" };
    let subkey = format!(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\{}\{}\FxProperties",
        flow, guid_only
    );
    let subkey_h = HSTRING::from(&subkey);
    let val_h = HSTRING::from(PKEY_FX_SFX_CLSID);
    let mut hkey = HKEY::default();
    let ok = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey_h.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
    };
    if ok.is_err() {
        return false;
    }

    let mut buf = [0u16; 128];
    let mut byte_len = (buf.len() * 2) as u32;
    let q = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(val_h.as_ptr()),
            None,
            None,
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut byte_len),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if q.is_err() {
        return false;
    }
    let len = (byte_len as usize / 2).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..len])
        .trim_end_matches('\0')
        .to_string();
    s.eq_ignore_ascii_case(APO_CLSID_STR) || s.eq_ignore_ascii_case(APO_MIC_CLSID_STR)
}

/// Reads the current peak level (0.0 .. 1.0) of the default Render or Capture endpoint.
pub fn get_default_peak_level(is_capture: bool) -> f32 {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let flow = if is_capture { eCapture } else { eRender };
        let val = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .ok()
            .and_then(|en| en.GetDefaultAudioEndpoint(flow, eConsole).ok())
            .and_then(|dev| dev.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None).ok())
            .and_then(|meter| meter.GetPeakValue().ok())
            .unwrap_or(0.0);
        if hr.is_ok() {
            CoUninitialize();
        }
        val.clamp(0.0, 1.0)
    }
}

/// Reads the current peak level (0.0 .. 1.0) of a specific endpoint by its MMDevice ID.
pub fn get_device_peak_level(device_id: &str) -> f32 {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let id_h = HSTRING::from(device_id);
        let val = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .ok()
            .and_then(|en| en.GetDevice(PCWSTR(id_h.as_ptr())).ok())
            .and_then(|dev| dev.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None).ok())
            .and_then(|meter| meter.GetPeakValue().ok())
            .unwrap_or(0.0);
        if hr.is_ok() {
            CoUninitialize();
        }
        val.clamp(0.0, 1.0)
    }
}

/// True when the current process runs elevated (Administrator).
pub fn is_elevated() -> bool {
    use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION};
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elev = TOKEN_ELEVATION::default();
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elev as *mut _ as *mut std::ffi::c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elev.TokenIsElevated != 0
    }
}

/// True when the APO COM class is registered in HKLM.
pub fn is_com_registered() -> bool {
    let subkey = format!(r"SOFTWARE\Classes\CLSID\{}\InprocServer32", APO_CLSID_STR);
    let subkey_h = HSTRING::from(&subkey);
    let mut hkey = HKEY::default();
    let ok = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey_h.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
    }
    .is_ok();
    if ok {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
    }
    ok
}

/// Relaunches the current executable with a UAC elevation prompt.
pub fn relaunch_as_admin() -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let cmd = format!(
        "Start-Process -FilePath '{}' -Verb RunAs",
        exe.display().to_string().replace('\'', "''")
    );
    let status = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &cmd])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("Elevación cancelada.".into())
    }
}

/// Restarts Windows Audio service (`audiosrv`) so `audiodg.exe` reloads APOs immediately.
pub fn restart_audio_service() -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", "Restart-Service audiosrv -Force"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Error lanzando PowerShell: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(format!("No se pudo reiniciar audiosrv: {}", err.trim()))
    }
}

pub fn list_active_devices() -> Result<Vec<AudioDevice>, String> {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let res = list_devices_inner();
        if hr.is_ok() {
            CoUninitialize();
        }
        res
    }
}

unsafe fn list_devices_inner() -> Result<Vec<AudioDevice>, String> {
    let enumerator: IMMDeviceEnumerator =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .map_err(|e| format!("CoCreateInstance failed: {e}"))?;

    let mut out = Vec::new();
    for (flow, is_capture) in [(eRender, false), (eCapture, true)] {
        let collection = enumerator
            .EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)
            .map_err(|e| format!("EnumAudioEndpoints failed: {e}"))?;
        let count = collection.GetCount().unwrap_or(0);
        for i in 0..count {
            if let Ok(dev) = collection.Item(i) {
                let id_pwstr = dev.GetId().map_err(|e| e.to_string())?;
                let id = id_pwstr.to_string().unwrap_or_default();
                let guid_only = id.rsplit('.').next().unwrap_or(&id).to_string();

                let mut name = guid_only.clone();
                if let Ok(store) = dev.OpenPropertyStore(STGM_READ) {
                    if let Ok(prop) = store.GetValue(&PKEY_DEVICE_FRIENDLY_NAME) {
                        let s = prop.to_string();
                        if !s.is_empty() {
                            name = s;
                        }
                    }
                }

                let apo_installed = check_apo_installed(&guid_only, is_capture);
                out.push(AudioDevice {
                    id,
                    guid_only,
                    name,
                    is_capture,
                    apo_installed,
                });
            }
        }
    }
    Ok(out)
}

fn set_reg_sz(hkey: HKEY, name: Option<&str>, value: &str) -> Result<(), String> {
    let name_h = name.map(HSTRING::from);
    let name_ptr = match &name_h {
        Some(h) => PCWSTR(h.as_ptr()),
        None => PCWSTR::null(),
    };
    let mut wide: Vec<u16> = value.encode_utf16().collect();
    wide.push(0);
    let bytes = unsafe {
        std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2)
    };
    let status = unsafe { RegSetValueExW(hkey, name_ptr, 0, REG_SZ, Some(bytes)) };
    if status.is_err() {
        Err(format!("RegSetValueExW failed: {:?}", status))
    } else {
        Ok(())
    }
}

fn set_reg_multi_sz(hkey: HKEY, name: &str, values: &[&str]) -> Result<(), String> {
    let name_h = HSTRING::from(name);
    let mut wide: Vec<u16> = Vec::new();
    for v in values {
        wide.extend(v.encode_utf16());
        wide.push(0);
    }
    wide.push(0); // double-null terminator
    let bytes = unsafe {
        std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2)
    };
    let status =
        unsafe { RegSetValueExW(hkey, PCWSTR(name_h.as_ptr()), 0, REG_MULTI_SZ, Some(bytes)) };
    if status.is_err() {
        Err(format!("RegSetValueExW (MULTI_SZ) failed: {:?}", status))
    } else {
        Ok(())
    }
}

fn set_reg_dword(hkey: HKEY, name: &str, value: u32) -> Result<(), String> {
    let name_h = HSTRING::from(name);
    let bytes = value.to_le_bytes();
    let status =
        unsafe { RegSetValueExW(hkey, PCWSTR(name_h.as_ptr()), 0, REG_DWORD, Some(&bytes)) };
    if status.is_err() {
        Err(format!("RegSetValueExW (DWORD) failed: {:?}", status))
    } else {
        Ok(())
    }
}

/// Copies `new_apo.dll` into `C:\ProgramData\NewAPO\new_apo.dll` (readable by `audiodg.exe` / LOCAL SERVICE)
/// and registers it as a COM InprocServer32 in HKLM.
pub fn register_com_dll(dll_path: &Path) -> Result<(), String> {
    let prog_data = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".to_string());
    let dest_dir = std::path::PathBuf::from(prog_data).join("NewAPO");
    std::fs::create_dir_all(&dest_dir)
        .map_err(|e| format!("Cannot create {}: {e}", dest_dir.display()))?;
    let dest_dll = dest_dir.join("new_apo.dll");
    let old_dll = dest_dir.join("new_apo.dll.old");
    if dll_path.exists() {
        let _ = std::fs::remove_file(&old_dll);
        if dest_dll.exists() {
            // Windows allows renaming a DLL even while loaded in audiodg.exe
            let _ = std::fs::rename(&dest_dll, &old_dll);
        }
        std::fs::copy(dll_path, &dest_dll)
            .map_err(|e| format!("Error copiando new_apo.dll a ProgramData: {e}"))?;
    }
    let final_path = if dest_dll.exists() {
        dest_dll
    } else {
        dll_path.to_path_buf()
    };
    let path_str = final_path.to_string_lossy().to_string();

    for (clsid, friendly) in [
        (APO_CLSID_STR, "New APO (Output)"),
        (APO_MIC_CLSID_STR, "New APO (Mic)"),
    ] {
        register_single_clsid(clsid, friendly, &path_str)?;
    }
    Ok(())
}

fn register_single_clsid(clsid: &str, friendly: &str, path_str: &str) -> Result<(), String> {
    let subkey = format!(r"SOFTWARE\Classes\CLSID\{}\InprocServer32", clsid);
    let subkey_h = HSTRING::from(&subkey);
    let mut hkey = HKEY::default();

    let status = unsafe {
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey_h.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
    };
    if status.is_err() {
        return Err(format!(
            "Failed to create CLSID key (run as Administrator): {:?}",
            status
        ));
    }

    let r1 = set_reg_sz(hkey, None, path_str);
    let r2 = set_reg_sz(hkey, Some("ThreadingModel"), "Both");
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    r1.and(r2)?;

    let apo_key = format!(
        r"SOFTWARE\Classes\AudioEngine\AudioProcessingObjects\{}",
        clsid
    );
    let apo_key_h = HSTRING::from(&apo_key);
    let mut ahkey = HKEY::default();
    let st2 = unsafe {
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(apo_key_h.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut ahkey,
            None,
        )
    };
    if st2.is_err() {
        return Err(format!(
            "Failed to create AudioProcessingObjects key: {:?}",
            st2
        ));
    }

    let _ = set_reg_sz(ahkey, Some("FriendlyName"), friendly);
    let _ = set_reg_sz(ahkey, Some("Copyright"), "New APO");
    let _ = set_reg_dword(ahkey, "MajorVersion", 1);
    let _ = set_reg_dword(ahkey, "MinorVersion", 0);
    let _ = set_reg_dword(ahkey, "Flags", 13);
    let _ = set_reg_dword(ahkey, "MinInputConnections", 1);
    let _ = set_reg_dword(ahkey, "MaxInputConnections", 1);
    let _ = set_reg_dword(ahkey, "MinOutputConnections", 1);
    let _ = set_reg_dword(ahkey, "MaxOutputConnections", 1);
    let _ = set_reg_dword(ahkey, "MaxInstances", 0xFFFF_FFFF);
    let _ = set_reg_dword(ahkey, "NumAPOInterfaces", 1);
    let _ = set_reg_sz(ahkey, Some("APOInterface0"), "{FD7F2B29-24D0-4B5C-B177-592C39F9CA10}");
    unsafe {
        let _ = RegCloseKey(ahkey);
    }
    Ok(())
}

pub fn unregister_com_dll() -> Result<(), String> {
    let subkey = format!(r"SOFTWARE\Classes\CLSID\{}", APO_CLSID_STR);
    let subkey_h = HSTRING::from(&subkey);
    let status = unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, PCWSTR(subkey_h.as_ptr())) };
    if status.is_err() {
        Err(format!("RegDeleteTreeW failed: {:?}", status))
    } else {
        Ok(())
    }
}

fn enable_privilege(name: &str) {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
        .is_err()
        {
            return;
        }
        let name_h = HSTRING::from(name);
        let mut luid = LUID::default();
        if LookupPrivilegeValueW(PCWSTR::null(), PCWSTR(name_h.as_ptr()), &mut luid).is_ok() {
            let mut tp = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                ..Default::default()
            };
            tp.Privileges[0].Luid = luid;
            tp.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
            let _ = AdjustTokenPrivileges(token, false, Some(&tp), 0, None, None);
        }
        let _ = CloseHandle(token);
    }
}

/// Takes ownership of an HKLM subkey and grants Administrators full access
/// (same mechanism Equalizer APO Configurator uses for TrustedInstaller-owned FxProperties).
fn grant_admin_access_hklm(subkey: &str) -> Result<(), String> {
    enable_privilege("SeTakeOwnershipPrivilege");
    enable_privilege("SeRestorePrivilege");
    enable_privilege("SeSecurityPrivilege");

    unsafe {
        let mut admin_sid = PSID::default();
        // BUILTIN\Administrators = S-1-5-32-544
        AllocateAndInitializeSid(
            &SECURITY_NT_AUTHORITY,
            2,
            32,  // SECURITY_BUILTIN_DOMAIN_RID
            544, // DOMAIN_ALIAS_RID_ADMINS
            0,
            0,
            0,
            0,
            0,
            0,
            &mut admin_sid,
        )
        .map_err(|e| format!("AllocateAndInitializeSid failed: {e}"))?;

        let obj_name = HSTRING::from(format!(r"MACHINE\{subkey}"));

        // 1. Set owner to Administrators
        let owner_res = SetNamedSecurityInfoW(
            PCWSTR(obj_name.as_ptr()),
            SE_REGISTRY_KEY,
            OWNER_SECURITY_INFORMATION,
            admin_sid,
            PSID::default(),
            None,
            None,
        );
        if owner_res.is_err() {
            FreeSid(admin_sid);
            return Err(format!(
                "SetNamedSecurityInfoW (Owner) failed (run as Administrator): {:?}",
                owner_res
            ));
        }

        // 2. Grant Administrators KEY_ALL_ACCESS
        let ea = EXPLICIT_ACCESS_W {
            grfAccessPermissions: KEY_ALL_ACCESS.0,
            grfAccessMode: GRANT_ACCESS,
            grfInheritance: NO_INHERITANCE,
            Trustee: TRUSTEE_W {
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_GROUP,
                ptstrName: windows::core::PWSTR(admin_sid.0 as *mut u16),
                ..Default::default()
            },
        };

        let mut new_dacl = std::ptr::null_mut();
        let acl_res = SetEntriesInAclW(Some(&[ea]), None, &mut new_dacl);
        if acl_res.is_err() {
            FreeSid(admin_sid);
            return Err(format!("SetEntriesInAclW failed: {:?}", acl_res));
        }

        let dacl_res = SetNamedSecurityInfoW(
            PCWSTR(obj_name.as_ptr()),
            SE_REGISTRY_KEY,
            DACL_SECURITY_INFORMATION,
            PSID::default(),
            PSID::default(),
            Some(new_dacl),
            None,
        );
        FreeSid(admin_sid);

        if dacl_res.is_err() {
            return Err(format!("SetNamedSecurityInfoW (DACL) failed: {:?}", dacl_res));
        }
        Ok(())
    }
}

fn open_hklm_write_with_takeown(subkey: &str) -> Result<HKEY, String> {
    let subkey_h = HSTRING::from(subkey);
    let mut hkey = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey_h.as_ptr()),
            0,
            KEY_WRITE,
            &mut hkey,
        )
    };
    if status.is_ok() {
        return Ok(hkey);
    }

    // Retry after taking ownership + granting Administrators write access
    grant_admin_access_hklm(subkey)?;
    let status2 = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey_h.as_ptr()),
            0,
            KEY_WRITE,
            &mut hkey,
        )
    };
    if status2.is_err() {
        Err(format!(
            "Cannot open {} even after takeown (run as Administrator): {:?}",
            subkey, status2
        ))
    } else {
        Ok(hkey)
    }
}

/// Attaches New APO as the Stream Effect (SFX) on a specific Render or Capture device.
pub fn attach_to_device(device: &AudioDevice) -> Result<(), String> {
    let flow = if device.is_capture { "Capture" } else { "Render" };
    let subkey = format!(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\{}\{}\FxProperties",
        flow, device.guid_only
    );
    let clsid = if device.is_capture {
        APO_MIC_CLSID_STR
    } else {
        APO_CLSID_STR
    };
    let hkey = open_hklm_write_with_takeown(&subkey)?;
    let r1 = set_reg_sz(hkey, Some(PKEY_FX_SFX_CLSID), clsid);
    let r2 = set_reg_multi_sz(hkey, PKEY_SFX_MODES, &[MODE_DEFAULT_GUID]);
    let _ = set_reg_dword(hkey, PKEY_DISABLE_SYSFX, 0);
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    r1.and(r2)
}

pub fn detach_from_device(device: &AudioDevice) -> Result<(), String> {
    let flow = if device.is_capture { "Capture" } else { "Render" };
    let subkey = format!(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\{}\{}\FxProperties",
        flow, device.guid_only
    );
    let val_h = HSTRING::from(PKEY_FX_SFX_CLSID);
    let hkey = open_hklm_write_with_takeown(&subkey)?;
    let del = unsafe { RegDeleteValueW(hkey, PCWSTR(val_h.as_ptr())) };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if del.is_err() {
        Err(format!("RegDeleteValueW failed: {:?}", del))
    } else {
        Ok(())
    }
}
