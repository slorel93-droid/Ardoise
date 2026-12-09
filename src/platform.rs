//! Tout ce qui dépend du système : aperçus de fichiers (PDF, miniatures Windows),
//! ouverture de fichiers, boîtes de dialogue.

use std::path::{Path, PathBuf};

pub enum Preview {
    /// Image RGBA prémultipliée.
    Image { w: usize, h: usize, rgba: Vec<u8>, pages: u32, premultiplied: bool },
    Text(String),
    None,
}

pub const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "gif", "bmp", "webp", "tif", "tiff", "ico"];
pub const TEXT_EXTS: &[&str] = &[
    "txt", "md", "csv", "log", "json", "xml", "ini", "cfg", "conf", "ps1", "bat", "cmd", "py", "rs", "c", "h", "cpp",
    "yaml", "yml", "sql", "html", "htm", "css", "js", "ts", "sh", "toml", "reg", "vbs",
];

pub fn ext_of(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn is_image_path(path: &Path) -> bool {
    IMAGE_EXTS.contains(&ext_of(path).as_str())
}

pub fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

/// Génère un aperçu (appelé depuis un thread de travail).
pub fn make_preview(path: &Path, page: u32) -> Preview {
    let ext = ext_of(path);
    if TEXT_EXTS.contains(&ext.as_str()) {
        if let Ok(bytes) = read_head(path, 6000) {
            let s = String::from_utf8_lossy(&bytes).replace('\r', "").replace('\t', "    ");
            let lines: Vec<&str> = s.lines().take(40).collect();
            return Preview::Text(lines.join("\n"));
        }
    }
    #[cfg(windows)]
    {
        if ext == "pdf" {
            match win::pdf_page(path, page) {
                Ok(p) => return p,
                Err(e) => eprintln!("PDF: {e:?}"),
            }
        }
        if let Ok(p) = win::shell_thumbnail(path, 256) {
            return p;
        }
    }
    let _ = page;
    Preview::None
}

fn read_head(path: &Path, n: usize) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let f = std::fs::File::open(path)?;
    let mut buf = Vec::with_capacity(n);
    f.take(n as u64).read_to_end(&mut buf)?;
    Ok(buf)
}

pub fn open_path(path: &str) {
    let _ = open::that_detached(path);
}

pub fn reveal_in_explorer(path: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", path))
            .spawn();
    }
    #[cfg(not(windows))]
    {
        if let Some(parent) = Path::new(path).parent() {
            let _ = open::that_detached(parent);
        }
    }
}

// ---------------------------------------------------------------- Dialogues

#[cfg(windows)]
pub fn pick_files(title: &str, images_only: bool) -> Vec<PathBuf> {
    let mut d = rfd::FileDialog::new().set_title(title);
    if images_only {
        d = d.add_filter("Images", IMAGE_EXTS);
    }
    d.pick_files().unwrap_or_default()
}
#[cfg(not(windows))]
pub fn pick_files(_title: &str, _images_only: bool) -> Vec<PathBuf> {
    Vec::new()
}

/// Choisit des dessins DWG / DXF.
#[cfg(windows)]
pub fn pick_cad() -> Vec<PathBuf> {
    rfd::FileDialog::new().set_title("Insérer un dessin DWG / DXF").add_filter("Dessins DWG / DXF", &["dwg", "dxf"]).pick_files().unwrap_or_default()
}
#[cfg(not(windows))]
pub fn pick_cad() -> Vec<PathBuf> {
    Vec::new()
}

/// Dessins DWG / DXF du dossier des ardoises (Documents/Ardoise) : sur tablette,
/// il n'y a pas de sélecteur de fichiers, on les propose dans le menu Insérer.
#[cfg(target_os = "android")]
pub fn list_cad_files() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(boards_dir())
        .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| matches!(ext_of(p).as_str(), "dwg" | "dxf")).collect())
        .unwrap_or_default();
    v.sort();
    v
}
#[cfg(not(target_os = "android"))]
pub fn list_cad_files() -> Vec<PathBuf> {
    Vec::new()
}

/// Choisit une présentation PowerPoint.
#[cfg(windows)]
pub fn pick_pptx() -> Option<PathBuf> {
    rfd::FileDialog::new().set_title("Importer depuis PowerPoint").add_filter("Présentations PowerPoint", &["pptx", "pptm", "ppsx", "potx"]).pick_file()
}
#[cfg(not(windows))]
pub fn pick_pptx() -> Option<PathBuf> {
    None
}

/// Présentations PowerPoint du dossier des ardoises (Android, menu Insérer).
#[cfg(target_os = "android")]
pub fn list_pptx_files() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(boards_dir())
        .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| crate::pptx::is_pptx_path(p)).collect())
        .unwrap_or_default();
    v.sort();
    v
}
#[cfg(not(target_os = "android"))]
pub fn list_pptx_files() -> Vec<PathBuf> {
    Vec::new()
}

/// Formes copiées depuis Office (format « Art::GVML ClipFormat » : un zip DrawingML).
#[cfg(windows)]
pub fn clipboard_office_shapes() -> Option<Vec<u8>> {
    use windows::core::w;
    use windows::Win32::Foundation::{HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    unsafe {
        let fmt = RegisterClipboardFormatW(w!("Art::GVML ClipFormat"));
        if fmt == 0 || IsClipboardFormatAvailable(fmt).is_err() {
            return None;
        }
        OpenClipboard(None).ok()?;
        let out = (|| {
            let h: HANDLE = GetClipboardData(fmt).ok()?;
            let hg = HGLOBAL(h.0);
            let p = GlobalLock(hg) as *const u8;
            if p.is_null() {
                return None;
            }
            let n = GlobalSize(hg);
            let v = std::slice::from_raw_parts(p, n).to_vec();
            let _ = GlobalUnlock(hg);
            Some(v)
        })();
        let _ = CloseClipboard();
        out
    }
}
#[cfg(not(windows))]
pub fn clipboard_office_shapes() -> Option<Vec<u8>> {
    // Linux / Android : pas de format Office dans le presse-papiers
    None
}

#[cfg(windows)]
pub fn pick_board() -> Option<PathBuf> {
    rfd::FileDialog::new().set_title("Ouvrir une ardoise").add_filter("Ardoise", &["ardoise"]).pick_file()
}
#[cfg(not(windows))]
pub fn pick_board() -> Option<PathBuf> {
    // Android : pas de sélecteur natif, les ardoises du dossier « Ardoise » sont
    // listées dans les récentes de l'écran d'accueil (voir `list_boards`).
    None
}

#[cfg(windows)]
pub fn save_dialog(title: &str, name: &str, filter: (&str, &[&str])) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(title).set_file_name(name).add_filter(filter.0, filter.1).save_file()
}
#[cfg(not(any(windows, target_os = "android")))]
pub fn save_dialog(_title: &str, name: &str, _filter: (&str, &[&str])) -> Option<PathBuf> {
    Some(std::env::temp_dir().join(name))
}
/// Android : enregistre directement dans le dossier des ardoises (Documents/Ardoise).
#[cfg(target_os = "android")]
pub fn save_dialog(_title: &str, name: &str, _filter: (&str, &[&str])) -> Option<PathBuf> {
    Some(boards_dir().join(name))
}

#[cfg(windows)]
pub fn confirm(title: &str, text: &str) -> bool {
    rfd::MessageDialog::new()
        .set_title(title)
        .set_description(text)
        .set_buttons(rfd::MessageButtons::YesNo)
        .set_level(rfd::MessageLevel::Warning)
        .show()
        == rfd::MessageDialogResult::Yes
}
#[cfg(not(windows))]
pub fn confirm(_title: &str, _text: &str) -> bool {
    true
}

/// Oui / Non / Annuler : Some(true) = enregistrer, Some(false) = ne pas enregistrer, None = annuler.
#[cfg(windows)]
pub fn ask_save(title: &str, text: &str) -> Option<bool> {
    match rfd::MessageDialog::new()
        .set_title(title)
        .set_description(text)
        .set_buttons(rfd::MessageButtons::YesNoCancel)
        .set_level(rfd::MessageLevel::Warning)
        .show()
    {
        rfd::MessageDialogResult::Yes => Some(true),
        rfd::MessageDialogResult::No => Some(false),
        _ => None,
    }
}
#[cfg(not(any(windows, target_os = "android")))]
pub fn ask_save(_title: &str, _text: &str) -> Option<bool> {
    Some(false)
}
/// Android : pas de boîte de dialogue bloquante, on enregistre toujours (aucune perte).
#[cfg(target_os = "android")]
pub fn ask_save(_title: &str, _text: &str) -> Option<bool> {
    Some(true)
}

#[cfg(windows)]
pub fn pick_spreadsheet() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Importer un tableau")
        .add_filter("Classeurs et CSV", &["xlsx", "xlsm", "xls", "xlsb", "ods", "csv", "tsv"])
        .pick_file()
}
#[cfg(not(windows))]
pub fn pick_spreadsheet() -> Option<PathBuf> {
    std::env::var("ARDOISE_TEST_SHEET").ok().map(PathBuf::from)
}

/// Imprimante choisie dans la boîte de dialogue Windows.
pub struct PrintTarget {
    pub hdc: isize,
    pub copies: u16,
}

#[cfg(windows)]
pub fn print_setup() -> Option<PrintTarget> {
    win::print_setup()
}
#[cfg(not(windows))]
pub fn print_setup() -> Option<PrintTarget> {
    None
}

/// Imprime une image. `size_mm` = taille exacte sur le papier (impression à
/// l'échelle, centrée sur la feuille) ; None = ajustée à la page.
/// Ok(Some(_)) = imprimé, avec un avertissement à afficher.
#[cfg(windows)]
pub fn print_image(t: PrintTarget, img: image::RgbaImage, title: &str, size_mm: Option<(f32, f32)>) -> Result<Option<String>, String> {
    win::print_image(t, img, title, size_mm)
}
#[cfg(not(windows))]
pub fn print_image(_t: PrintTarget, _img: image::RgbaImage, _title: &str, _size_mm: Option<(f32, f32)>) -> Result<Option<String>, String> {
    Err("impression disponible uniquement sous Windows".into())
}

#[cfg(not(target_os = "android"))]
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("Ardoise");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

// ---------------------------------------------------------------- Android

/// Hors Android : pas de stylet géré (ARDOISE_TEST_STYLUS_ERASE=1 pour les tests).
#[cfg(not(target_os = "android"))]
pub fn stylus_erasing() -> bool {
    std::env::var_os("ARDOISE_TEST_STYLUS_ERASE").is_some()
}

/// Hors Android : uniquement pour les tests (ARDOISE_TEST_INSETS=gauche,haut,droite,bas en pixels).
#[cfg(not(target_os = "android"))]
pub fn system_insets_px() -> Option<[f32; 4]> {
    let v: Vec<f32> = std::env::var("ARDOISE_TEST_INSETS").ok()?.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    (v.len() == 4).then(|| [v[0], v[1], v[2], v[3]])
}

#[cfg(target_os = "android")]
struct AndroidEnv {
    app: winit::platform::android::activity::AndroidApp,
    vm: usize,
    activity: usize,
    data: PathBuf,
    boards: PathBuf,
}

#[cfg(target_os = "android")]
static ANDROID: std::sync::OnceLock<AndroidEnv> = std::sync::OnceLock::new();

/// À appeler au tout début de `android_main`, avant de créer l'application.
#[cfg(target_os = "android")]
pub fn android_init(app: &winit::platform::android::activity::AndroidApp) {
    let data = app.internal_data_path().unwrap_or_else(std::env::temp_dir).join("Ardoise");
    let _ = std::fs::create_dir_all(&data);
    // Dossier visible depuis le gestionnaire de fichiers, sinon dossier privé de l'appli.
    let shared = PathBuf::from("/storage/emulated/0/Documents/Ardoise");
    let writable = std::fs::create_dir_all(&shared).is_ok() && {
        let probe = shared.join(".ecriture");
        let ok = std::fs::write(&probe, b"ok").is_ok();
        let _ = std::fs::remove_file(&probe);
        ok
    };
    let boards = if writable {
        shared
    } else {
        app.external_data_path().unwrap_or_else(|| data.clone()).join("Ardoises")
    };
    let _ = std::fs::create_dir_all(&boards);
    let _ = ANDROID.set(AndroidEnv { app: app.clone(), vm: app.vm_as_ptr() as usize, activity: app.activity_as_ptr() as usize, data, boards });
}

/// (JavaVM*, jobject de l'activité) pour les appels JNI.
#[cfg(target_os = "android")]
pub fn android_jni() -> Option<(usize, usize)> {
    ANDROID.get().map(|a| (a.vm, a.activity))
}

#[cfg(target_os = "android")]
pub fn data_dir() -> PathBuf {
    let dir = ANDROID.get().map(|a| a.data.clone()).unwrap_or_else(|| std::env::temp_dir().join("Ardoise"));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Marges (gauche, haut, droite, bas), en pixels physiques, couvertes par les barres
/// du système (barre de navigation, barre des tâches des tablettes). Sur une tablette
/// en paysage, elles cachaient le bas de la barre d'outils et des panneaux.
#[cfg(target_os = "android")]
pub fn system_insets_px() -> Option<[f32; 4]> {
    let a = ANDROID.get()?;
    let win = a.app.native_window()?;
    let (w, h) = (win.width(), win.height());
    let r = a.app.content_rect();
    if r.right <= r.left || r.bottom <= r.top {
        return None; // pas encore connu
    }
    Some([r.left.max(0) as f32, r.top.max(0) as f32, (w - r.right).max(0) as f32, (h - r.bottom).max(0) as f32])
}

/// S Pen : bouton latéral maintenu ou bout gomme → la pointe gomme.
#[cfg(target_os = "android")]
pub fn stylus_erasing() -> bool {
    winit::platform::android::stylus_state() & 0b110 != 0
}

/// Dossier où sont enregistrées les ardoises sur Android.
#[cfg(target_os = "android")]
pub fn boards_dir() -> PathBuf {
    ANDROID.get().map(|a| a.boards.clone()).unwrap_or_else(data_dir)
}

/// Ardoises présentes dans le dossier des ardoises (les plus récentes d'abord).
#[cfg(target_os = "android")]
pub fn list_boards() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(boards_dir())
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| ext_of(p) == "ardoise").collect())
        .unwrap_or_default();
    v.sort_by_key(|p| std::cmp::Reverse(std::fs::metadata(p).and_then(|m| m.modified()).ok()));
    v
}

// ---------------------------------------------------------------- Windows

#[cfg(windows)]
mod win {
    use super::Preview;
    use std::path::Path;
    use windows::core::HSTRING;

    pub fn pdf_page(path: &Path, page: u32) -> windows::core::Result<Preview> {
        use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
        use windows::Storage::StorageFile;
        use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
        unsafe {
            let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
        }
        let hpath = HSTRING::from(path.as_os_str());
        let file = StorageFile::GetFileFromPathAsync(&hpath)?.join()?;
        let doc = PdfDocument::LoadFromFileAsync(&file)?.join()?;
        let count = doc.PageCount()?;
        if count == 0 {
            return Ok(Preview::None);
        }
        let p = doc.GetPage(page.min(count - 1))?;
        let opts = PdfPageRenderOptions::new()?;
        let size = p.Size()?;
        let target_w: u32 = 1200;
        opts.SetDestinationWidth(target_w)?;
        let _ = size;
        let stream = InMemoryRandomAccessStream::new()?;
        p.RenderWithOptionsToStreamAsync(&stream, &opts)?.join()?;
        let len = stream.Size()? as u32;
        let input = stream.GetInputStreamAt(0)?;
        let reader = DataReader::CreateDataReader(&input)?;
        reader.LoadAsync(len)?.join()?;
        let mut buf = vec![0u8; len as usize];
        reader.ReadBytes(&mut buf)?;
        match image::load_from_memory(&buf) {
            Ok(img) => {
                let img = img.to_rgba8();
                let (w, h) = (img.width() as usize, img.height() as usize);
                Ok(Preview::Image { w, h, rgba: img.into_raw(), pages: count, premultiplied: false })
            }
            Err(_) => Ok(Preview::None),
        }
    }

    pub fn print_setup() -> Option<super::PrintTarget> {
        use windows::Win32::UI::Controls::Dialogs::{PrintDlgW, PD_NOPAGENUMS, PD_NOSELECTION, PD_RETURNDC, PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGW};
        use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
        unsafe {
            let mut pd = PRINTDLGW {
                lStructSize: std::mem::size_of::<PRINTDLGW>() as u32,
                hwndOwner: GetForegroundWindow(),
                Flags: PD_RETURNDC | PD_NOPAGENUMS | PD_NOSELECTION | PD_USEDEVMODECOPIESANDCOLLATE,
                nCopies: 1,
                ..Default::default()
            };
            if PrintDlgW(&mut pd).as_bool() && !pd.hDC.is_invalid() {
                Some(super::PrintTarget { hdc: pd.hDC.0 as isize, copies: pd.nCopies.max(1) })
            } else {
                None
            }
        }
    }

    pub fn print_image(t: super::PrintTarget, img: image::RgbaImage, title: &str, size_mm: Option<(f32, f32)>) -> Result<Option<String>, String> {
        use windows::core::PCWSTR;
        use windows::Win32::Graphics::Gdi::{
            DeleteDC, GetDeviceCaps, SetBrushOrgEx, SetStretchBltMode, StretchDIBits, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
            DIB_RGB_COLORS, HALFTONE, HDC, HORZRES, LOGPIXELSX, LOGPIXELSY, PHYSICALHEIGHT, PHYSICALOFFSETX, PHYSICALOFFSETY,
            PHYSICALWIDTH, SRCCOPY, VERTRES,
        };
        use windows::Win32::Storage::Xps::{EndDoc, EndPage, StartDocW, StartPage, DOCINFOW};
        unsafe {
            let hdc = HDC(t.hdc as *mut core::ffi::c_void);
            let pw = GetDeviceCaps(Some(hdc), HORZRES);
            let ph = GetDeviceCaps(Some(hdc), VERTRES);
            if pw <= 0 || ph <= 0 {
                let _ = DeleteDC(hdc);
                return Err("imprimante non disponible".into());
            }
            let mut warn = None;
            // orientation automatique : on fait pivoter l'image si besoin
            let turn = (img.width() > img.height()) != (pw > ph) && img.width() != img.height();
            let img = if turn { image::imageops::rotate90(&img) } else { img };
            let (iw, ih) = (img.width() as i32, img.height() as i32);
            let (x, y, dw, dh) = match size_mm {
                Some((w_mm, h_mm)) => {
                    // taille réelle : millimètres -> points de l'imprimante, centré sur la feuille physique
                    let (w_mm, h_mm) = if turn { (h_mm, w_mm) } else { (w_mm, h_mm) };
                    let dpx = GetDeviceCaps(Some(hdc), LOGPIXELSX).max(1) as f32;
                    let dpy = GetDeviceCaps(Some(hdc), LOGPIXELSY).max(1) as f32;
                    let fw = GetDeviceCaps(Some(hdc), PHYSICALWIDTH).max(pw);
                    let fh = GetDeviceCaps(Some(hdc), PHYSICALHEIGHT).max(ph);
                    let ox = GetDeviceCaps(Some(hdc), PHYSICALOFFSETX);
                    let oy = GetDeviceCaps(Some(hdc), PHYSICALOFFSETY);
                    let dw = (w_mm / 25.4 * dpx).round() as i32;
                    let dh = (h_mm / 25.4 * dpy).round() as i32;
                    let tol = (dpx / 25.4 * 2.0) as i32; // 2 mm
                    if dw > fw + tol || dh > fh + tol {
                        warn = Some(format!(
                            "Le papier de l'imprimante ({:.0} × {:.0} mm) est plus petit que le format choisi : les bords sont coupés, l'échelle est respectée.",
                            fw as f32 / dpx * 25.4,
                            fh as f32 / dpy * 25.4
                        ));
                    }
                    ((fw - dw) / 2 - ox, (fh - dh) / 2 - oy, dw, dh)
                }
                None => {
                    let s = (pw as f32 * 0.97 / iw as f32).min(ph as f32 * 0.97 / ih as f32);
                    let (dw, dh) = ((iw as f32 * s) as i32, (ih as f32 * s) as i32);
                    ((pw - dw) / 2, (ph - dh) / 2, dw, dh)
                }
            };
            let mut bgra = img.into_raw();
            for px in bgra.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
            let name = HSTRING::from(title);
            let di = DOCINFOW { cbSize: std::mem::size_of::<DOCINFOW>() as i32, lpszDocName: PCWSTR(name.as_ptr()), ..Default::default() };
            if StartDocW(hdc, &di) <= 0 {
                let _ = DeleteDC(hdc);
                return Err("impossible de démarrer l'impression".into());
            }
            let mut bi = BITMAPINFO::default();
            bi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: iw,
                biHeight: -ih,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            for _ in 0..t.copies.max(1) {
                StartPage(hdc);
                SetStretchBltMode(hdc, HALFTONE);
                let _ = SetBrushOrgEx(hdc, 0, 0, None);
                StretchDIBits(hdc, x, y, dw, dh, 0, 0, iw, ih, Some(bgra.as_ptr() as *const core::ffi::c_void), &bi, DIB_RGB_COLORS, SRCCOPY);
                EndPage(hdc);
            }
            EndDoc(hdc);
            let _ = DeleteDC(hdc);
            Ok(warn)
        }
    }

    pub fn shell_thumbnail(path: &Path, size: i32) -> windows::core::Result<Preview> {
        use windows::Win32::Foundation::SIZE;
        use windows::Win32::Graphics::Gdi::{
            DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
            DIB_RGB_COLORS, HGDIOBJ,
        };
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_RESIZETOFIT};

        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let hpath = HSTRING::from(path.as_os_str());
            let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&hpath, None)?;
            let hbmp = factory.GetImage(SIZE { cx: size, cy: size }, SIIGBF_RESIZETOFIT)?;
            let mut bm = BITMAP::default();
            let got = GetObjectW(
                HGDIOBJ(hbmp.0),
                std::mem::size_of::<BITMAP>() as i32,
                Some(&mut bm as *mut BITMAP as *mut core::ffi::c_void),
            );
            if got == 0 || bm.bmWidth <= 0 || bm.bmHeight == 0 {
                let _ = DeleteObject(HGDIOBJ(hbmp.0));
                return Ok(Preview::None);
            }
            let w = bm.bmWidth;
            let h = bm.bmHeight.abs();
            let mut bi = BITMAPINFO::default();
            bi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            let mut buf = vec![0u8; (w * h * 4) as usize];
            let hdc = GetDC(None);
            let lines = GetDIBits(
                hdc,
                hbmp,
                0,
                h as u32,
                Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
                &mut bi,
                DIB_RGB_COLORS,
            );
            ReleaseDC(None, hdc);
            let _ = DeleteObject(HGDIOBJ(hbmp.0));
            if lines == 0 {
                return Ok(Preview::None);
            }
            // BGRA -> RGBA
            let mut any_alpha = false;
            for px in buf.chunks_exact_mut(4) {
                px.swap(0, 2);
                if px[3] != 0 {
                    any_alpha = true;
                }
            }
            if !any_alpha {
                for px in buf.chunks_exact_mut(4) {
                    px[3] = 255;
                }
            }
            Ok(Preview::Image { w: w as usize, h: h as usize, rgba: buf, pages: 0, premultiplied: true })
        }
    }
}

// ---------------------------------------------------------------- capture d'écran

/// Image RGBA (non prémultipliée) de tout le bureau (tous les écrans).
pub struct ScreenGrab {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
    /// Écrans, en pixels de l'image : x, y, largeur, hauteur ; triés de gauche à droite.
    pub monitors: Vec<[usize; 4]>,
    /// Index de l'écran principal dans `monitors`.
    pub primary: usize,
    /// Écran affiché au départ (celui où se trouve la souris).
    pub start: usize,
    /// Position du coin haut-gauche de l'image sur le bureau (pixels physiques).
    pub origin: (i32, i32),
}

/// Capture tous les écrans. La fenêtre d'Ardoise est réduite pendant la prise de vue,
/// puis restaurée ; `done` est appelé depuis un thread de travail.
#[cfg(windows)]
pub fn grab_screen_async(done: impl FnOnce(Result<ScreenGrab, String>) + Send + 'static) {
    use core::ffi::c_void;
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
    use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SetForegroundWindow, ShowWindow, SW_MINIMIZE, SW_RESTORE};
    unsafe {
        let hwnd = GetActiveWindow();
        let raw = hwnd.0 as isize;
        let mut cur = POINT::default();
        let cursor = GetCursorPos(&mut cur).is_ok().then_some((cur.x, cur.y));
        std::thread::spawn(move || {
            let hwnd = HWND(raw as *mut c_void);
            if raw != 0 {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
            }
            // laisse le temps à l'animation de réduction de se terminer
            std::thread::sleep(std::time::Duration::from_millis(550));
            let res = win_capture::capture(cursor);
            if raw != 0 {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
            done(res);
        });
    }
}

#[cfg(windows)]
mod win_capture {
    use super::ScreenGrab;
    use windows::core::BOOL;
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC, GetDIBits,
        GetMonitorInfoW, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HDC,
        HGDIOBJ, HMONITOR, MONITORINFO, SRCCOPY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, MONITORINFOF_PRIMARY, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    };

    unsafe extern "system" fn collect(mon: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        let list = unsafe { &mut *(data.0 as *mut Vec<(RECT, bool)>) };
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if unsafe { GetMonitorInfoW(mon, &mut mi) }.as_bool() {
            list.push((mi.rcMonitor, mi.dwFlags & MONITORINFOF_PRIMARY != 0));
        }
        BOOL(1)
    }

    pub fn capture(cursor: Option<(i32, i32)>) -> Result<ScreenGrab, String> {
        unsafe {
            // bureau virtuel = rectangle englobant tous les écrans
            let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
            let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
            if w <= 0 || h <= 0 {
                return Err("écran introuvable".into());
            }
            let mut mons: Vec<(RECT, bool)> = Vec::new();
            let _ = EnumDisplayMonitors(None, None, Some(collect), LPARAM(&mut mons as *mut _ as isize));
            mons.sort_by_key(|(r, _)| (r.left, r.top));

            let screen = GetDC(None);
            if screen.is_invalid() {
                return Err("accès à l'écran refusé".into());
            }
            let mem = CreateCompatibleDC(Some(screen));
            let bmp = CreateCompatibleBitmap(screen, w, h);
            let old = SelectObject(mem, HGDIOBJ(bmp.0));
            let ok = BitBlt(mem, 0, 0, w, h, Some(screen), x, y, SRCCOPY | CAPTUREBLT).is_ok();
            let mut bi = BITMAPINFO::default();
            bi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
            let lines = GetDIBits(mem, bmp, 0, h as u32, Some(buf.as_mut_ptr() as *mut core::ffi::c_void), &mut bi, DIB_RGB_COLORS);
            SelectObject(mem, old);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            if !ok || lines == 0 {
                return Err("la capture a échoué".into());
            }
            for px in buf.chunks_exact_mut(4) {
                px.swap(0, 2); // BGRA -> RGBA
                px[3] = 255;
            }
            let clampu = |v: i32, max: i32| v.clamp(0, max) as usize;
            let mut monitors = Vec::new();
            let (mut primary, mut start) = (0, None);
            for (i, (r, prim)) in mons.iter().enumerate() {
                let (l, t) = (clampu(r.left - x, w), clampu(r.top - y, h));
                let (rr, b) = (clampu(r.right - x, w), clampu(r.bottom - y, h));
                if rr <= l || b <= t {
                    continue;
                }
                if *prim {
                    primary = monitors.len();
                }
                if let Some((cx, cy)) = cursor {
                    if cx >= r.left && cx < r.right && cy >= r.top && cy < r.bottom {
                        start = Some(monitors.len());
                    }
                }
                let _ = i;
                monitors.push([l, t, rr - l, b - t]);
            }
            if monitors.is_empty() {
                monitors.push([0, 0, w as usize, h as usize]);
            }
            let start = start.unwrap_or(primary);
            Ok(ScreenGrab { w: w as usize, h: h as usize, rgba: buf, monitors, primary, start, origin: (x, y) })
        }
    }
}

/// Hors Windows : uniquement pour les tests (ARDOISE_FAKE_SHOT=image ; deux images
/// séparées par « ; » simulent deux écrans côte à côte).
#[cfg(not(windows))]
pub fn grab_screen_async(done: impl FnOnce(Result<ScreenGrab, String>) + Send + 'static) {
    std::thread::spawn(move || {
        let res = (|| {
            let spec = std::env::var("ARDOISE_FAKE_SHOT").map_err(|_| "capture d'écran disponible uniquement sous Windows".to_string())?;
            let imgs: Vec<image::RgbaImage> =
                spec.split(';').map(|p| image::open(p).map(|i| i.to_rgba8()).map_err(|e| e.to_string())).collect::<Result<_, _>>()?;
            let w: u32 = imgs.iter().map(|i| i.width()).sum();
            let h: u32 = imgs.iter().map(|i| i.height()).max().unwrap_or(1);
            let mut all = image::RgbaImage::from_pixel(w, h, image::Rgba([0, 0, 0, 255]));
            let mut monitors = Vec::new();
            let mut x = 0;
            for im in &imgs {
                image::imageops::overlay(&mut all, im, x as i64, 0);
                monitors.push([x as usize, 0, im.width() as usize, im.height() as usize]);
                x += im.width();
            }
            Ok(ScreenGrab { w: w as usize, h: h as usize, rgba: all.into_raw(), monitors, primary: 0, start: 0, origin: (0, 0) })
        })();
        done(res);
    });
}

// ---------------------------------------------------------------- reconnaissance de texte (OCR)

/// Reconnaît le texte d'une image RGBA avec le moteur OCR intégré à Windows 10/11
/// (aucun téléchargement : il utilise les langues installées dans Windows).
#[cfg(windows)]
pub fn ocr(w: usize, h: usize, rgba: &[u8]) -> Result<String, String> {
    win_ocr::run(w, h, rgba).map_err(|e| {
        let m = e.message();
        if m.is_empty() { format!("erreur OCR {:?}", e.code()) } else { m.to_string() }
    })?
}

#[cfg(windows)]
mod win_ocr {
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;

    pub fn run(w: usize, h: usize, rgba: &[u8]) -> windows::core::Result<Result<String, String>> {
        unsafe {
            let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
        }
        // moteur : langues de l'utilisateur, sinon la première langue OCR installée
        let engine = match OcrEngine::TryCreateFromUserProfileLanguages() {
            Ok(e) => e,
            Err(_) => {
                let langs = OcrEngine::AvailableRecognizerLanguages()?;
                if langs.Size()? == 0 {
                    return Ok(Err("aucune langue OCR n'est installée dans Windows".into()));
                }
                OcrEngine::TryCreateFromLanguage(&langs.GetAt(0)?)?
            }
        };
        // Le texte d'écran est petit : on agrandit l'image (meilleure reconnaissance),
        // dans la limite acceptée par le moteur.
        let max = OcrEngine::MaxImageDimension().unwrap_or(2600).max(256) as f32;
        let Some(img) = image::RgbaImage::from_raw(w as u32, h as u32, rgba.to_vec()) else {
            return Ok(Err("image invalide".into()));
        };
        let big = w.max(h) as f32;
        let s = if big * 2.0 <= max { 2.0 } else { (max / big).min(1.0) };
        let img = if (s - 1.0).abs() > 0.01 {
            let (nw, nh) = (((w as f32 * s) as u32).max(1), ((h as f32 * s) as u32).max(1));
            image::imageops::resize(&img, nw, nh, image::imageops::FilterType::CatmullRom)
        } else {
            img
        };
        let (iw, ih) = (img.width() as i32, img.height() as i32);
        let mut bgra = img.into_raw();
        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        let writer = DataWriter::new()?;
        writer.WriteBytes(&bgra)?;
        let buffer = writer.DetachBuffer()?;
        let bmp = SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, iw, ih)?;
        let bmp = SoftwareBitmap::ConvertWithAlpha(&bmp, BitmapPixelFormat::Bgra8, BitmapAlphaMode::Premultiplied)?;
        let result = engine.RecognizeAsync(&bmp)?.join()?;
        let lines = result.Lines()?;
        let mut out = Vec::new();
        for i in 0..lines.Size()? {
            out.push(lines.GetAt(i)?.Text()?.to_string_lossy());
        }
        Ok(Ok(out.join("\n")))
    }
}

/// Hors Windows : uniquement pour les tests (ARDOISE_FAKE_OCR=texte renvoyé).
#[cfg(not(windows))]
pub fn ocr(_w: usize, _h: usize, _rgba: &[u8]) -> Result<String, String> {
    std::env::var("ARDOISE_FAKE_OCR").map(|t| t.replace("\\n", "\n")).map_err(|_| "reconnaissance de texte disponible uniquement sous Windows".into())
}
