//! Windows Shell integration for directory-tree actions.
use std::{
    ffi::OsString,
    io,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};
use windows::{
    Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
    Win32::{
        Foundation::RPC_E_CHANGED_MODE,
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize},
        UI::Shell::{
            BHID_Transfer, FOLDERID_RecycleBinFolder, IShellItem, ITransferSource, KF_FLAG_DEFAULT,
            SEE_MASK_FLAG_NO_UI, SEE_MASK_IDLIST, SEE_MASK_NOASYNC, SHCreateItemFromParsingName,
            SHELLEXECUTEINFOW, SHGetIDListFromObject, SHGetKnownFolderItem,
            SHOpenFolderAndSelectItems, ShellExecuteExW, TSF_NORMAL,
        },
    },
    core::{PCWSTR, Result as ShellResult},
};

fn shell_path(canonical: &Path) -> Vec<u16> {
    let wide: Vec<u16> = canonical.as_os_str().encode_wide().collect();
    let prefix: Vec<u16> = r"\\?\".encode_utf16().collect();
    let unc: Vec<u16> = r"UNC\".encode_utf16().collect();
    // The Shell accepts ordinary drive and network paths. Only shorten the
    // verbatim spelling when the filesystem resolves it back to the same item.
    let ordinary = wide.strip_prefix(prefix.as_slice()).map(|rest| {
        let name = if let Some(server) = rest.strip_prefix(unc.as_slice()) {
            [r"\\".encode_utf16().collect::<Vec<_>>().as_slice(), server].concat()
        } else {
            rest.to_vec()
        };
        PathBuf::from(OsString::from_wide(&name))
    });
    let selected =
        ordinary.filter(|p| p.is_absolute() && p.canonicalize().ok().as_deref() == Some(canonical));
    selected
        .as_deref()
        .unwrap_or(canonical)
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect()
}

fn with_shell_item<T>(
    path: &Path,
    action: impl FnOnce(IShellItem) -> ShellResult<T>,
) -> io::Result<T> {
    let name = shell_path(path);
    let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if init != RPC_E_CHANGED_MODE {
        init.ok().map_err(io::Error::other)?;
    }
    let result =
        unsafe { SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None) }.and_then(action);
    // S_FALSE acquires a reference too. All Shell interfaces drop before the apartment.
    if init.is_ok() {
        unsafe { CoUninitialize() };
    }
    result.map_err(io::Error::other)
}

fn with_item_id(
    path: &Path,
    action: impl FnOnce(*const windows::Win32::UI::Shell::Common::ITEMIDLIST) -> ShellResult<()>,
) -> io::Result<()> {
    with_shell_item(path, |item| unsafe {
        let id = SHGetIDListFromObject(&item)?;
        let result = action(id);
        CoTaskMemFree(Some(id.cast()));
        result
    })
}

pub fn reveal_in_explorer(path: &Path) -> io::Result<()> {
    with_item_id(&path.canonicalize()?, |id| unsafe {
        SHOpenFolderAndSelectItems(id, None, 0)
    })
}

pub fn open_default(path: &Path) -> io::Result<()> {
    with_item_id(path, |id| {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_IDLIST | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpIDList: id.cast_mut().cast(),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe { ShellExecuteExW(&mut info) }
    })
}

pub(crate) fn recycle(target: &crate::TreeTarget) -> io::Result<()> {
    with_shell_item(target.path(), |item| unsafe {
        let parent = item.GetParent()?;
        let transfer: ITransferSource = parent.BindToHandler(None, &BHID_Transfer)?;
        let bin: IShellItem =
            SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None)?;
        // Resolve both providers first, then recheck the identity the user confirmed.
        target.validate().map_err(|e| {
            windows::core::Error::new(windows::Win32::Foundation::E_ABORT, e.to_string())
        })?;
        // RecycleItem returns the new Shell item. It has no permanent-delete branch.
        transfer.RecycleItem(&item, &bin, TSF_NORMAL.0 as u32)?;
        Ok(())
    })
}
