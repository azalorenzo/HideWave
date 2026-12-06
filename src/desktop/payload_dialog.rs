use hidewave::messages::{Language, Message};
use std::path::{Path, PathBuf};

pub fn pick(
    frame: &eframe::Frame,
    folder: &Path,
    lang: Language,
    assess: impl Fn(&[PathBuf]) -> Result<String, String> + 'static,
) -> Result<Option<Vec<PathBuf>>, Message> {
    #[cfg(windows)]
    {
        windows::pick(frame, folder, lang, assess).map_err(|error| {
            Message::new(
                format!("No se pudo abrir el selector de archivos. {error}"),
                format!("Could not open the file picker. {error}"),
            )
        })
    }
    #[cfg(not(windows))]
    {
        let result = rfd::FileDialog::new()
            .set_parent(frame)
            .set_title(lang.text("Archivos para ocultar", "Files to hide"))
            .set_directory(folder)
            .pick_files();
        if let Some(paths) = &result {
            assess(paths).map_err(|error| Message::new(error.clone(), error))?;
        }
        Ok(result)
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::ffi::{OsString, c_void};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    use ::windows::Win32::Foundation::{E_FAIL, ERROR_CANCELLED, HWND, S_FALSE};
    use ::windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
        CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx,
    };
    use ::windows::Win32::UI::Shell::*;
    use ::windows::core::{Error, HRESULT, HSTRING, Interface, Ref, Result, implement};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    const CAPACITY_LABEL: u32 = 0x4100;
    type Assess = dyn Fn(&[PathBuf]) -> std::result::Result<String, String>;

    struct ComApartment;

    impl Drop for ComApartment {
        fn drop(&mut self) {
            // Balances this thread's successful CoInitializeEx call.
            unsafe {
                CoUninitialize();
            }
        }
    }

    pub(super) fn pick(
        frame: &eframe::Frame,
        folder: &Path,
        lang: Language,
        assess: impl Fn(&[PathBuf]) -> std::result::Result<String, String> + 'static,
    ) -> Result<Option<Vec<PathBuf>>> {
        let window = frame
            .window_handle()
            .map_err(|_| Error::from_hresult(E_FAIL))?;
        let RawWindowHandle::Win32(window) = window.as_raw() else {
            return Err(Error::from_hresult(E_FAIL));
        };
        let hwnd = HWND(window.hwnd.get() as *mut c_void);
        // The dialog and its event sink stay on the UI thread, and the frame owns the parent HWND.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
            let _apartment = ComApartment;
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetTitle(&HSTRING::from(
                lang.text("Archivos para ocultar", "Files to hide"),
            ))?;
            dialog.SetOptions(
                dialog.GetOptions()?
                    | FOS_ALLOWMULTISELECT
                    | FOS_FORCEFILESYSTEM
                    | FOS_FILEMUSTEXIST
                    | FOS_PATHMUSTEXIST
                    | FOS_DONTADDTORECENT,
            )?;
            let folder = HSTRING::from_wide(&folder.as_os_str().encode_wide().collect::<Vec<_>>());
            if let Ok(item) =
                SHCreateItemFromParsingName::<_, _, IShellItem>(&folder, None::<&IBindCtx>)
            {
                dialog.SetDefaultFolder(&item)?;
            }
            let customized: IFileDialogCustomize = dialog.cast()?;
            let empty_selection = assess(&[]).unwrap_or_else(|message| message);
            customized.AddText(CAPACITY_LABEL, &HSTRING::from(empty_selection))?;
            let events: IFileDialogEvents = SelectionEvents {
                assess: Box::new(assess),
                lang,
            }
            .into();
            let cookie = dialog.Advise(&events)?;
            let result = dialog.Show(Some(hwnd));
            dialog.Unadvise(cookie)?;
            match result {
                Ok(()) => paths(dialog.GetResults()?).map(Some),
                Err(error) if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => Ok(None),
                Err(error) => Err(error),
            }
        }
    }

    fn paths(items: IShellItemArray) -> Result<Vec<PathBuf>> {
        // Windows transfers each null-terminated path using CoTaskMemAlloc.
        unsafe {
            let count = items.GetCount()?;
            (0..count)
                .map(|index| {
                    let path = items.GetItemAt(index)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                    let result = PathBuf::from(OsString::from_wide(path.as_wide()));
                    CoTaskMemFree(Some(path.0.cast()));
                    Ok(result)
                })
                .collect()
        }
    }

    #[implement(IFileDialogEvents)]
    struct SelectionEvents {
        assess: Box<Assess>,
        lang: Language,
    }

    fn set_capacity(dialog: &IFileDialog, message: &str) -> Result<()> {
        let custom: IFileDialogCustomize = dialog.cast()?;
        // The control is created before subscribing this sink.
        unsafe { custom.SetControlLabel(CAPACITY_LABEL, &HSTRING::from(message)) }
    }

    impl IFileDialogEvents_Impl for SelectionEvents_Impl {
        fn OnFileOk(&self, dialog: Ref<'_, IFileDialog>) -> Result<()> {
            let dialog = dialog.ok()?;
            let open: IFileOpenDialog = dialog.cast()?;
            // GetResults supplies the validated selection at this stage, including typed names.
            let selection = unsafe { open.GetResults() }.and_then(paths);
            let message = match selection {
                Ok(files) => (self.assess)(&files),
                Err(error) => Err(format!(
                    "{} {error}",
                    self.lang.text(
                        "No se pudo comprobar la selección.",
                        "Could not verify the selection."
                    )
                )),
            };
            if let Err(message) = message {
                let _ = set_capacity(dialog, &message);
                return Err(Error::from_hresult(S_FALSE));
            }
            Ok(())
        }

        fn OnFolderChanging(&self, _: Ref<'_, IFileDialog>, _: Ref<'_, IShellItem>) -> Result<()> {
            Ok(())
        }

        fn OnFolderChange(&self, dialog: Ref<'_, IFileDialog>) -> Result<()> {
            let message = (self.assess)(&[]).unwrap_or_else(|message| message);
            set_capacity(dialog.ok()?, &message)
        }

        fn OnSelectionChange(&self, dialog: Ref<'_, IFileDialog>) -> Result<()> {
            let dialog = dialog.ok()?;
            let open: IFileOpenDialog = dialog.cast()?;
            // The shell can report an empty selection or a directory while the user browses.
            let mut files = unsafe { open.GetSelectedItems() }
                .and_then(paths)
                .unwrap_or_default();
            files.retain(|path| !path.is_dir());
            let message = (self.assess)(&files).unwrap_or_else(|message| message);
            set_capacity(dialog, &message)
        }

        fn OnShareViolation(
            &self,
            _: Ref<'_, IFileDialog>,
            _: Ref<'_, IShellItem>,
        ) -> Result<FDE_SHAREVIOLATION_RESPONSE> {
            Ok(FDESVR_DEFAULT)
        }
        fn OnTypeChange(&self, _: Ref<'_, IFileDialog>) -> Result<()> {
            Ok(())
        }
        fn OnOverwrite(
            &self,
            _: Ref<'_, IFileDialog>,
            _: Ref<'_, IShellItem>,
        ) -> Result<FDE_OVERWRITE_RESPONSE> {
            Ok(FDEOR_DEFAULT)
        }
    }
}
