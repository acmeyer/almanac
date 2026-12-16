//! A single small file served from memory. No account, network, or OneDrive client.
use std::mem::{offset_of, size_of};
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use windows_sys::{
    Win32::Storage::{CloudFilters::*, FileSystem::*},
    core::w,
};

use super::{NAME, ORIGINAL, check_hr, wide};

// The single local provider test can simulate loss of connectivity and retry.
pub(super) static OFFLINE: AtomicBool = AtomicBool::new(false);

// Windows requests data when the first reader opens the online-only file. The whole
// fixture fits in one page, so the transfer starts at offset zero and ends at EOF.
unsafe extern "system" fn fetch(info: *const CF_CALLBACK_INFO, _: *const CF_CALLBACK_PARAMETERS) {
    // SAFETY: Windows keeps the callback info alive until this callback returns.
    let info = unsafe { &*info };
    let op = CF_OPERATION_INFO {
        StructSize: size_of::<CF_OPERATION_INFO>() as u32,
        Type: CF_OPERATION_TYPE_TRANSFER_DATA,
        ConnectionKey: info.ConnectionKey,
        TransferKey: info.TransferKey,
        RequestKey: info.RequestKey,
        ..Default::default()
    };
    let offline = OFFLINE.load(Ordering::SeqCst);
    let mut params = CF_OPERATION_PARAMETERS {
        ParamSize: (offset_of!(CF_OPERATION_PARAMETERS, Anonymous) + size_of::<CF_OPERATION_PARAMETERS_0_0>()) as u32,
        Anonymous: CF_OPERATION_PARAMETERS_0 {
            TransferData: CF_OPERATION_PARAMETERS_0_0 {
                CompletionStatus: if offline {
                    windows_sys::Win32::Foundation::STATUS_CLOUD_FILE_NETWORK_UNAVAILABLE
                } else {
                    0
                },
                Buffer: if offline { ptr::null() } else { ORIGINAL.as_ptr().cast() },
                Length: ORIGINAL.len() as i64,
                ..Default::default()
            },
        },
    };
    // SAFETY: the tagged union contains TransferData and the bytes have static lifetime.
    unsafe { CfExecute(&op, &mut params) };
}

pub(super) struct Root {
    path: Vec<u16>,
    connection: Option<CF_CONNECTION_KEY>,
}

impl Root {
    pub(super) fn create(folder: &Path) -> Result<Self> {
        let path = wide(folder);
        let registration = CF_SYNC_REGISTRATION {
            StructSize: size_of::<CF_SYNC_REGISTRATION>() as u32,
            ProviderName: w!("Almanac test"),
            ProviderVersion: w!("1.0"),
            ..Default::default()
        };
        let policies = CF_SYNC_POLICIES {
            StructSize: size_of::<CF_SYNC_POLICIES>() as u32,
            Hydration: CF_HYDRATION_POLICY { Primary: CF_HYDRATION_POLICY_FULL, ..Default::default() },
            Population: CF_POPULATION_POLICY { Primary: CF_POPULATION_POLICY_ALWAYS_FULL, ..Default::default() },
            ..Default::default()
        };
        // SAFETY: fresh temporary directory, nul-terminated strings and sized structures.
        let hr = unsafe { CfRegisterSyncRoot(path.as_ptr(), &registration, &policies, CF_REGISTER_FLAG_NONE) };
        check_hr(hr, "CfRegisterSyncRoot")?;
        let mut root = Self { path, connection: None };
        static CALLBACKS: [CF_CALLBACK_REGISTRATION; 2] = [
            CF_CALLBACK_REGISTRATION { Type: CF_CALLBACK_TYPE_FETCH_DATA, Callback: Some(fetch) },
            CF_CALLBACK_REGISTRATION { Type: CF_CALLBACK_TYPE_NONE, Callback: None },
        ];
        let mut key = 0;
        // SAFETY: the callback table is static and terminated. key is a valid output pointer.
        let hr = unsafe {
            CfConnectSyncRoot(root.path.as_ptr(), CALLBACKS.as_ptr(), ptr::null(), CF_CONNECT_FLAG_NONE, &mut key)
        };
        check_hr(hr, "CfConnectSyncRoot")?;
        root.connection = Some(key);

        let name = wide(Path::new(NAME));
        let mut file = CF_PLACEHOLDER_CREATE_INFO {
            RelativeFileName: name.as_ptr(),
            FsMetadata: CF_FS_METADATA {
                BasicInfo: FILE_BASIC_INFO { FileAttributes: FILE_ATTRIBUTE_NORMAL, ..Default::default() },
                FileSize: ORIGINAL.len() as i64,
            },
            FileIdentity: NAME.as_ptr().cast(),
            FileIdentityLength: NAME.len() as u32,
            Flags: CF_PLACEHOLDER_CREATE_FLAG_MARK_IN_SYNC,
            ..Default::default()
        };
        // SAFETY: both strings and the single placeholder entry live through the call.
        let hr = unsafe {
            CfCreatePlaceholders(root.path.as_ptr(), &mut file, 1, CF_CREATE_FLAG_STOP_ON_ERROR, ptr::null_mut())
        };
        check_hr(hr, "CfCreatePlaceholders")?;
        check_hr(file.Result, "creating the placeholder")?;
        Ok(root)
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        // SAFETY: this guard owns only a successfully registered temporary root and its connection.
        unsafe {
            if let Some(key) = self.connection {
                CfDisconnectSyncRoot(key);
            }
            CfUnregisterSyncRoot(self.path.as_ptr());
        }
    }
}
