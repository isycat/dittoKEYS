//! Windows USB serial discovery for Drop's SAM-BA loader.
//! https://github.com/qmk/qmk_udev/blob/main/50-qmk.rules identifies Massdrop
//! SAM-BA as 03EB:6124. This is shared with other SAM-BA devices. The caller
//! must still check the protocol, chip and firmware before trusting the port.
//! https://github.com/Massdrop/mdloader/blob/master/mdloader_win32.c uses
//! exclusive 115200 8N1. Discovery here never opens or probes serial devices.

use std::{
    ffi::OsString,
    fs::{File, OpenOptions},
    io,
    os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle},
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Devices::{Communication::*, DeviceAndDriverInstallation::*},
        Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, INVALID_HANDLE_VALUE},
        System::{Ioctl::GUID_DEVINTERFACE_COMPORT, Registry::*},
    },
    core::w,
};

fn port_number(name: &str) -> Option<u16> {
    let digits = name.strip_prefix("COM")?;
    let n = digits.parse::<u16>().ok()?;
    (n != 0 && !digits.starts_with(['0', '+'])).then_some(n)
}

fn samba(id: &str) -> bool {
    let upper = id.to_ascii_uppercase();
    let [bus, device, serial] = upper.split('\\').collect::<Vec<_>>()[..] else {
        return false;
    };
    bus == "USB"
        && !serial.is_empty()
        && matches!(device, "VID_03EB&PID_6124" | "VID_03EB&PID_6124&MI_00")
}

struct Devices(HDEVINFO);
impl Drop for Devices {
    fn drop(&mut self) {
        // SAFETY: this wrapper owns one valid device information set.
        unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

fn failure(operation: &str) -> String {
    format!("{operation}: {}", io::Error::last_os_error())
}

fn port_name(set: &Devices, device: &SP_DEVINFO_DATA) -> Result<String, String> {
    // SAFETY: device belongs to this live set. The query needs only read access.
    let key = unsafe {
        SetupDiOpenDevRegKey(
            set.0,
            device,
            DICS_FLAG_GLOBAL,
            0,
            DIREG_DEV,
            KEY_QUERY_VALUE,
        )
    };
    if key == INVALID_HANDLE_VALUE {
        return Err(failure("Cannot access the loader's serial port name"));
    }
    let mut name = [0u16; 9];
    let mut bytes = size_of_val(&name) as u32;
    // SAFETY: the initialized buffer holds exactly 'bytes' bytes, and the key
    // is closed once on both success and failure.
    let status = unsafe {
        let result = RegGetValueW(
            key,
            null(),
            w!("PortName"),
            RRF_RT_REG_SZ,
            null_mut(),
            name.as_mut_ptr().cast(),
            &mut bytes,
        );
        RegCloseKey(key);
        result
    };
    if status != ERROR_SUCCESS {
        return Err(format!(
            "Cannot read loader port name: {}",
            io::Error::from_raw_os_error(status as i32)
        ));
    }
    let name = String::from_utf16_lossy(&name[..(bytes as usize / 2).saturating_sub(1)]);
    port_number(&name).ok_or("Invalid loader COM port name")?;
    Ok(name)
}

// SetupAPI requires a variable-size path immediately after its DWORD header.
// cbSize is the size of the Windows header type, including native ABI padding.
#[repr(C)]
struct Detail {
    size: u32,
    path: [u16; 1024],
}

fn interfaces() -> Result<Vec<(String, OsString)>, String> {
    let guid = &GUID_DEVINTERFACE_COMPORT;
    // SAFETY: valid class GUID, no enumerator or parent window required.
    let raw = unsafe {
        SetupDiGetClassDevsW(
            guid,
            null(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    };
    if raw == INVALID_HANDLE_VALUE as isize {
        return Err(failure("Cannot list Windows serial devices"));
    }
    let set = Devices(raw);
    let mut ports = Vec::new();
    for index in 0.. {
        let mut interface = SP_DEVICE_INTERFACE_DATA {
            cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        // SAFETY: the set remains live and the output has its required cbSize.
        if unsafe { SetupDiEnumDeviceInterfaces(set.0, null(), guid, index, &mut interface) } == 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_NO_MORE_ITEMS as i32) {
                break;
            }
            return Err(format!("Cannot enumerate serial devices: {err}"));
        }
        let mut device = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        let mut detail = Detail {
            size: size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32,
            path: [0; 1024],
        };
        // SAFETY: Detail provides aligned header and trailing UTF-16 storage.
        // Report the full allocated byte length. Never use truncated results.
        if unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                set.0,
                &interface,
                (&raw mut detail).cast(),
                size_of::<Detail>() as u32,
                null_mut(),
                &mut device,
            )
        } == 0
        {
            return Err(failure("Cannot identify a serial interface"));
        }
        let mut instance = [0u16; MAX_DEVICE_ID_LEN as usize];
        // SAFETY: the output length is in UTF-16 code units.
        if unsafe {
            SetupDiGetDeviceInstanceIdW(
                set.0,
                &device,
                instance.as_mut_ptr(),
                instance.len() as u32,
                null_mut(),
            )
        } == 0
        {
            return Err(failure("Cannot read serial device identity"));
        }
        let id = String::from_utf16_lossy(&instance);
        if !samba(id.trim_end_matches('\0')) {
            continue;
        }
        let len = detail
            .path
            .iter()
            .position(|&x| x == 0)
            .ok_or("Invalid loader path")?;
        let path = OsString::from_wide(&detail.path[..len]);
        ports.push((port_name(&set, &device)?, path));
    }
    ports.sort_by_key(|(name, _)| port_number(name));
    if ports.windows(2).any(|p| p[0].0 == p[1].0) {
        return Err("Multiple loader devices report the same COM port".into());
    }
    Ok(ports)
}

type Interface = (String, OsString);

fn needs_refresh(state: &super::Check, current: &[Interface], error: Option<&str>) -> bool {
    state.interfaces != current
        || state.port_error.as_deref() != error
        || state.ports.iter().ne(current.iter().map(|(name, _)| name))
}

// A COM alias can survive interface reassignment. Preserve the paths across
// panel remounts so that finishing a successful review isn't itself a removal.
#[cfg(any(feature = "loader-test", test))]
fn disconnected(state: &super::Check, current: &[Interface]) -> bool {
    state.interfaces.iter().any(|old| !current.contains(old))
        || state
            .ports
            .iter()
            .any(|old| !current.iter().any(|(name, _)| name == old))
}

fn refresh(state: &mut super::Check, current: Vec<Interface>, error: Option<String>) {
    #[cfg(feature = "loader-test")]
    if state.approval.is_some() && (error.is_some() || disconnected(state, &current)) {
        state.invalidate();
        state.status = Some(Err(
            "Bootloader connection changed. Review the device again.".into(),
        ));
    }
    // A verified update normally removes the loader on restart. Preserve
    // both the result and reconnect action while updating discovery state.
    state.ports = current.iter().map(|(name, _)| name.clone()).collect();
    state.interfaces = current;
    state.port_error = error;
}

fn idle(s: &crate::editor::Editor) -> Option<u64> {
    let state = &s.files.loader;
    (s.page == crate::editor::Page::Update && !s.busy && !state.running).then_some(state.generation)
}

/// Mount once on the Firmware page. Compost cancels this loop on unmount.
/// Only SetupAPI and read-only registry lookup run on the I/O dispatcher.
/// The worker never captures editor state or opens a device.
pub(super) fn watch(ui: super::Ui) {
    use compost_ui::{Dispatcher, launch_once, on, time::delay};
    use std::time::Duration;

    if cfg!(test) {
        return;
    }
    launch_once(async move {
        loop {
            if let Some(generation) = ui.with(idle) {
                let (current, error) = match on(Dispatcher::Io, async { interfaces() }).await {
                    Ok(list) => (list, None),
                    Err(message) => (Vec::new(), Some(message)),
                };
                if ui.with(|s| {
                    idle(s) == Some(generation)
                        && needs_refresh(&s.files.loader, &current, error.as_deref())
                }) {
                    ui.with_mut(|s| {
                        if idle(s) == Some(generation) {
                            refresh(&mut s.files.loader, current, error);
                        }
                    });
                }
            }
            delay(Duration::from_millis(750)).await;
        }
    });
}

pub fn open(name: &str) -> Result<File, String> {
    port_number(name).ok_or("Invalid COM port name")?;
    // Re-enumerate on selection and open the device interface path, so a
    // reassigned DOS COM alias cannot redirect the open to an unrelated port.
    let (_, path) = interfaces()?
        .into_iter()
        .find(|(n, _)| n == name)
        .ok_or("SAM-BA loader is no longer present on this port")?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(path)
        .map_err(|e| format!("Cannot open {name} exclusively: {e}"))?;
    let handle = file.as_raw_handle();
    // Binary, DTR and RTS enabled. Disable all flow control and filtering so
    // 0x00, XON and XOFF survive binary replies unchanged.
    let dcb = DCB {
        DCBlength: size_of::<DCB>() as u32,
        BaudRate: 115200,
        ByteSize: 8,
        Parity: NOPARITY,
        StopBits: ONESTOPBIT,
        _bitfield: 1 | (1 << 4) | (1 << 12),
        XonChar: 17,
        XoffChar: 19,
        ..Default::default()
    };
    // A read returns available bytes immediately, or waits up to 500 ms
    // for the first byte. A timeout produces a zero-byte synchronous read.
    let timeouts = COMMTIMEOUTS {
        ReadIntervalTimeout: u32::MAX,
        ReadTotalTimeoutMultiplier: u32::MAX,
        ReadTotalTimeoutConstant: 500,
        WriteTotalTimeoutMultiplier: 0,
        WriteTotalTimeoutConstant: 500,
    };
    // SAFETY: file owns the live handle and both initialized structs outlive the calls.
    if unsafe { SetCommState(handle, &dcb) == 0 || SetCommTimeouts(handle, &timeouts) == 0 } {
        return Err(failure("Cannot configure the loader serial connection"));
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watcher_only_schedules_scans_for_an_idle_firmware_page() {
        let mut editor = crate::editor::Editor::default();
        assert_eq!(idle(&editor), None);
        editor.page = crate::editor::Page::Update;
        let token = idle(&editor).unwrap();
        editor.busy = true;
        assert_eq!(idle(&editor), None);
        editor.busy = false;
        editor.files.loader.running = true;
        assert_eq!(idle(&editor), None);
        editor.files.loader.running = false;
        editor.files.loader.invalidate();
        assert_ne!(idle(&editor), Some(token));
    }

    #[test]
    fn watcher_detects_reassignment_and_preserves_completed_status() {
        let a = ("COM4".to_owned(), OsString::from("first"));
        let b = ("COM4".to_owned(), OsString::from("replacement"));
        let extra = ("COM6".to_owned(), OsString::from("other"));
        let ports = [a.clone()];
        let mut state = super::super::Check::default();
        assert!(needs_refresh(&state, &ports, None));
        refresh(&mut state, ports.to_vec(), None);
        assert!(!needs_refresh(&state, &ports, None));
        assert!(!disconnected(&state, &ports));
        assert!(!disconnected(&state, &[a, extra]));
        assert!(disconnected(&state, &[b]));
        assert!(disconnected(&state, &[]));
        state.status = Some(Ok("Restart requested".into()));
        refresh(&mut state, vec![], Some("Enumeration unavailable".into()));
        assert!(state.ports.is_empty());
        assert_eq!(state.status, Some(Ok("Restart requested".into())));
        assert!(!needs_refresh(&state, &[], Some("Enumeration unavailable")));
        assert!(needs_refresh(&state, &[], None));
        refresh(&mut state, vec![], None);
        assert!(state.port_error.is_none());
        assert!(!needs_refresh(&state, &[], None));
    }

    #[test]
    fn only_complete_usb_instance_ids_match() {
        assert!(samba(r"USB\VID_03EB&PID_6124\123"));
        assert!(samba(r"usb\vid_03eb&pid_6124&mi_00\7&123&0"));
        for id in [
            r"USB\VID_04D8&PID_EED2\123",
            r"USB\VID_03EB&PID_61240\123",
            r"HID\VID_03EB&PID_6124\123",
            r"USB\VID_03EB&PID_6124\",
            r"USB\VID_03EB&PID_6124&MI_01\123",
            r"USB\VID_03EB&PID_6124\1\2",
        ] {
            assert!(!samba(id), "{id}");
        }
    }

    #[test]
    fn only_canonical_com_names_are_allowed() {
        assert_eq!(port_number("COM1"), Some(1));
        assert_eq!(port_number("COM201"), Some(201));
        for name in [
            "COM",
            "COM0",
            "COM01",
            "COM+1",
            "COM65536",
            "COM1:",
            r"\\.\COM1",
            "COM1\0x",
            "LPT1",
        ] {
            assert_eq!(port_number(name), None, "{name}");
        }
    }
}
