//! Explorer supplies CF_HDROP as an HGLOBAL handle, not a pointer to an HDROP.
//! Send owned paths back to GPUI after the OLE callback returns.
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{cell::Cell, ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
use windows::{
    Win32::{
        Foundation::{HWND, POINTL},
        System::{Com::*, Ole::*, SystemServices::MODIFIERKEYS_FLAGS},
        UI::Shell::{DragQueryFileW, HDROP},
    },
    core::{Ref, Result, implement},
};

type Files = Vec<PathBuf>;
#[implement(IDropTarget)]
struct Target {
    tx: async_channel::Sender<Files>,
    supported: Cell<bool>,
}
fn format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as _,
        ..Default::default()
    }
}
// SAFETY: caller keeps the CF_HDROP storage medium alive for the entire read.
unsafe fn paths(h: HDROP) -> Files {
    if h.is_invalid() {
        return vec![];
    }
    unsafe {
        let count = DragQueryFileW(h, u32::MAX, None);
        (0..count)
            .filter_map(|i| {
                let n = DragQueryFileW(h, i, None) as usize;
                if n == 0 {
                    return None;
                }
                let mut buf = vec![0; n + 1];
                let read = DragQueryFileW(h, i, Some(&mut buf)) as usize;
                (read == n).then(|| PathBuf::from(OsString::from_wide(&buf[..n])))
            })
            .collect()
    }
}
#[allow(non_snake_case)]
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        e: *mut DROPEFFECT,
    ) -> Result<()> {
        self.supported
            .set(unsafe { data.ok()?.QueryGetData(&format()).is_ok() });
        self.DragOver(keys, pt, e)
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            *e = if self.supported.get() {
                *e & DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            }
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        self.supported.set(false);
        Ok(())
    }
    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        e: *mut DROPEFFECT,
    ) -> Result<()> {
        unsafe {
            let allowed = *e & DROPEFFECT_COPY;
            *e = DROPEFFECT_NONE;
            if allowed == DROPEFFECT_NONE || !self.supported.replace(false) {
                return Ok(());
            }
            let mut medium = data.ok()?.GetData(&format())?;
            let files = paths(HDROP(medium.u.hGlobal.0));
            ReleaseStgMedium(&mut medium);
            if !files.is_empty() && self.tx.try_send(files).is_ok() {
                *e = DROPEFFECT_COPY
            }
        }
        Ok(())
    }
}

pub fn install(window: &gpui::Window) -> Option<async_channel::Receiver<Files>> {
    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
    else {
        return None;
    };
    let hwnd = HWND(handle.hwnd.get() as _);
    let (tx, rx) = async_channel::unbounded();
    let target: IDropTarget = Target {
        tx,
        supported: Cell::new(false),
    }
    .into();
    // GPUI registers its target before creating the view and revokes the current
    // target when destroying the HWND. RegisterDragDrop retains the COM reference.
    unsafe {
        RevokeDragDrop(hwnd).ok()?;
        RegisterDragDrop(hwnd, &target).ok()?;
    }
    Some(rx)
}

#[test]
fn explorer_unicode_multifile() {
    use windows::Win32::{Foundation::GlobalFree, System::Memory::*, UI::Shell::DROPFILES};
    let names = [r"C:\资料\演示 A.pdf", r"C:\资料\演示 B.PDF"];
    let utf16: Vec<u16> = format!("{}\0{}\0\0", names[0], names[1])
        .encode_utf16()
        .collect();
    unsafe {
        let offset = size_of::<DROPFILES>();
        let mem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, offset + utf16.len() * 2).unwrap();
        let ptr = GlobalLock(mem).cast::<u8>();
        assert!(!ptr.is_null());
        ptr.cast::<DROPFILES>().write_unaligned(DROPFILES {
            pFiles: offset as _,
            fWide: true.into(),
            ..Default::default()
        });
        std::ptr::copy_nonoverlapping(utf16.as_ptr(), ptr.add(offset).cast(), utf16.len());
        let _ = GlobalUnlock(mem);
        assert_eq!(paths(HDROP(mem.0)), names.map(PathBuf::from));
        let _ = GlobalFree(Some(mem));
    }
}

#[test]
fn explorer_shell_drop() -> crate::library::Fallible<()> {
    use windows::{
        Win32::UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName},
        core::HSTRING,
    };
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("演示 文献.pdf");
    std::fs::write(&file, b"shell test")?;
    unsafe {
        OleInitialize(None)?;
        {
            let item: IShellItem =
                SHCreateItemFromParsingName(&HSTRING::from(file.as_os_str()), None)?;
            let data: IDataObject = item.BindToHandler(None, &BHID_DataObject)?;
            let (tx, rx) = async_channel::unbounded();
            let target: IDropTarget = Target {
                tx,
                supported: Cell::new(false),
            }
            .into();
            let mut effect = DROPEFFECT_COPY;
            target.DragEnter(&data, MODIFIERKEYS_FLAGS(0), POINTL::default(), &mut effect)?;
            assert_eq!(effect, DROPEFFECT_COPY);
            target.DragLeave()?;
            assert!(rx.is_empty());
            target.DragEnter(&data, MODIFIERKEYS_FLAGS(0), POINTL::default(), &mut effect)?;
            target.Drop(&data, MODIFIERKEYS_FLAGS(0), POINTL::default(), &mut effect)?;
            assert_eq!(effect, DROPEFFECT_COPY);
            assert_eq!(rx.try_recv()?, [file]);
            assert!(rx.is_empty());
        }
        OleUninitialize();
    }
    Ok(())
}
