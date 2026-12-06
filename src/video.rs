//! Enregistrement vidéo d'une zone de l'écran en MP4 (H.264 + voix du micro en AAC).
//! Windows : Media Foundation et WASAPI, intégrés à Windows 10/11 (rien à installer).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;

pub const FPS: u32 = 20;

pub struct RecOptions {
    /// Zone en coordonnées de l'écran (pixels physiques) : x, y, largeur, hauteur.
    pub rect: [i32; 4],
    pub mic: bool,
    pub path: PathBuf,
}

/// État partagé entre l'interface et le thread d'enregistrement.
#[derive(Default)]
pub struct RecCtl {
    /// 0 = en cours, 1 = arrêter et garder, 2 = annuler.
    pub stop: AtomicU8,
    pub paused: AtomicBool,
    /// Durée enregistrée (ms).
    pub millis: AtomicU64,
    /// Niveau du micro (0..1000).
    pub level: AtomicU32,
    /// 0 = pas de micro, 1 = micro actif, 2 = micro indisponible.
    pub mic: AtomicU8,
    /// Vrai quand F9 fonctionne partout (raccourci global enregistré).
    pub hotkey: AtomicBool,
    /// Vrai une fois l'enregistrement réellement démarré.
    pub running: AtomicBool,
    /// Enregistrement de l'ardoise : la zone suit la fenêtre si on la déplace.
    pub follow: AtomicBool,
    /// Coin haut-gauche actuel de la zone (pixels de l'écran), mis à jour par l'interface.
    pub origin: [AtomicI32; 2],
}

impl RecCtl {
    pub fn stopping(&self) -> u8 {
        self.stop.load(Ordering::Relaxed)
    }
}

/// Dossier des vidéos : « Vidéos\Ardoise ».
pub fn video_dir() -> PathBuf {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::Shell::{FOLDERID_Videos, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
        if let Ok(p) = SHGetKnownFolderPath(&FOLDERID_Videos, KF_FLAG_DEFAULT, None) {
            let s = p.to_string().unwrap_or_default();
            windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const core::ffi::c_void));
            if !s.is_empty() {
                return PathBuf::from(s).join("Ardoise");
            }
        }
    }
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Videos")
        .join("Ardoise")
}

/// Nom de fichier horodaté : « Ardoise 2026-12-04 14h05m33.mp4 ».
pub fn new_video_path() -> PathBuf {
    let dir = video_dir();
    let _ = std::fs::create_dir_all(&dir);
    let stamp = local_stamp();
    let mut p = dir.join(format!("Ardoise {stamp}.mp4"));
    let mut n = 2;
    while p.exists() {
        p = dir.join(format!("Ardoise {stamp} ({n}).mp4"));
        n += 1;
    }
    p
}

#[cfg(windows)]
fn local_stamp() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}h{:02}m{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

#[cfg(not(windows))]
fn local_stamp() -> String {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!("{s}")
}

/// Démarre l'enregistrement dans un thread ; `done` reçoit le fichier (None = annulé).
pub fn start(opts: RecOptions, ctl: Arc<RecCtl>, done: impl FnOnce(Result<Option<PathBuf>, String>) + Send + 'static) {
    std::thread::spawn(move || {
        let path = opts.path.clone();
        let res = imp::run(&opts, &ctl);
        ctl.running.store(false, Ordering::Relaxed);
        let res = match res {
            Ok(()) if ctl.stopping() == 2 => {
                let _ = std::fs::remove_file(&path);
                Ok(None)
            }
            Ok(()) => Ok(Some(path)),
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                Err(e)
            }
        };
        done(res);
    });
}

/// Conversion BGRA (haut en bas) → NV12, BT.709 plage limitée.
#[allow(dead_code)]
fn bgra_to_nv12(src: &[u8], w: usize, h: usize, out: &mut Vec<u8>) {
    out.clear();
    out.resize(w * h * 3 / 2, 0);
    let (y_plane, uv_plane) = out.split_at_mut(w * h);
    for y in 0..h {
        let row = &src[y * w * 4..(y + 1) * w * 4];
        let dst = &mut y_plane[y * w..(y + 1) * w];
        for x in 0..w {
            let (b, g, r) = (row[x * 4] as i32, row[x * 4 + 1] as i32, row[x * 4 + 2] as i32);
            dst[x] = (16 + ((47 * r + 157 * g + 16 * b + 128) >> 8)).clamp(16, 235) as u8;
        }
    }
    for y in (0..h).step_by(2) {
        for x in (0..w).step_by(2) {
            let (mut r, mut g, mut b) = (0i32, 0i32, 0i32);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let i = ((y + dy) * w + (x + dx)) * 4;
                b += src[i] as i32;
                g += src[i + 1] as i32;
                r += src[i + 2] as i32;
            }
            let (r, g, b) = (r / 4, g / 4, b / 4);
            let u = 128 + ((-26 * r - 87 * g + 112 * b + 128) >> 8);
            let v = 128 + ((112 * r - 102 * g - 10 * b + 128) >> 8);
            let i = (y / 2) * w + x;
            uv_plane[i] = u.clamp(16, 240) as u8;
            uv_plane[i + 1] = v.clamp(16, 240) as u8;
        }
    }
}

// ====================================================================== Windows

#[cfg(windows)]
mod imp {
    use super::*;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};
    use windows::core::HSTRING;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED};
    use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT, VK_F9};
    use windows::Win32::UI::WindowsAndMessaging::*;

    const HNS: i64 = 10_000_000; // unités de 100 ns par seconde

    // ------------------------------------------------------------------
    // Media Foundation est chargé seulement au moment d'enregistrer : sur les
    // éditions « N » de Windows (sans Media Feature Pack) ces DLL n'existent pas,
    // et un import direct empêcherait Ardoise de démarrer.
    use core::ffi::c_void;
    use windows::core::{Interface, HRESULT, PCWSTR};

    type FnStartup = unsafe extern "system" fn(u32, u32) -> HRESULT;
    type FnShutdown = unsafe extern "system" fn() -> HRESULT;
    type FnOut = unsafe extern "system" fn(*mut *mut c_void) -> HRESULT;
    type FnAttrs = unsafe extern "system" fn(*mut *mut c_void, u32) -> HRESULT;
    type FnBuffer = unsafe extern "system" fn(u32, *mut *mut c_void) -> HRESULT;
    type FnWriter = unsafe extern "system" fn(PCWSTR, *mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT;

    struct Mf {
        startup: FnStartup,
        shutdown: FnShutdown,
        create_attributes: FnAttrs,
        create_media_type: FnOut,
        create_memory_buffer: FnBuffer,
        create_sample: FnOut,
        create_sink_writer: FnWriter,
    }

    static MF: std::sync::OnceLock<Result<Mf, String>> = std::sync::OnceLock::new();

    fn mf() -> Result<&'static Mf, String> {
        MF.get_or_init(|| unsafe {
            use windows::core::{s, w};
            use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
            let missing = || "Media Foundation est absent de ce Windows (édition « N » ? installez le « Media Feature Pack »)".to_string();
            let plat = LoadLibraryW(w!("mfplat.dll")).map_err(|_| missing())?;
            let rw = LoadLibraryW(w!("mfreadwrite.dll")).map_err(|_| missing())?;
            macro_rules! get {
                ($m:expr, $n:expr) => {
                    std::mem::transmute(GetProcAddress($m, $n).ok_or_else(missing)?)
                };
            }
            Ok(Mf {
                startup: get!(plat, s!("MFStartup")),
                shutdown: get!(plat, s!("MFShutdown")),
                create_attributes: get!(plat, s!("MFCreateAttributes")),
                create_media_type: get!(plat, s!("MFCreateMediaType")),
                create_memory_buffer: get!(plat, s!("MFCreateMemoryBuffer")),
                create_sample: get!(plat, s!("MFCreateSample")),
                create_sink_writer: get!(rw, s!("MFCreateSinkWriterFromURL")),
            })
        })
        .as_ref()
        .map_err(|e| e.clone())
    }

    unsafe fn out<T: Interface>(f: impl FnOnce(*mut *mut c_void) -> HRESULT) -> windows::core::Result<T> {
        unsafe {
            let mut p = std::ptr::null_mut();
            f(&mut p).ok()?;
            if p.is_null() {
                return Err(windows::core::Error::from(windows::Win32::Foundation::E_POINTER));
            }
            Ok(T::from_raw(p))
        }
    }

    // mf() a déjà réussi quand ces fonctions sont appelées (vérifié dans run()).
    #[allow(non_snake_case)]
    unsafe fn MFCreateMediaType() -> windows::core::Result<IMFMediaType> {
        unsafe { out(|p| (mf().unwrap().create_media_type)(p)) }
    }
    #[allow(non_snake_case)]
    unsafe fn MFCreateSample() -> windows::core::Result<IMFSample> {
        unsafe { out(|p| (mf().unwrap().create_sample)(p)) }
    }
    #[allow(non_snake_case)]
    unsafe fn MFCreateMemoryBuffer(n: u32) -> windows::core::Result<IMFMediaBuffer> {
        unsafe { out(|p| (mf().unwrap().create_memory_buffer)(n, p)) }
    }
    const RATE: u32 = 48_000;

    fn err(ctx: &str, e: windows::core::Error) -> String {
        let m = e.message();
        if m.is_empty() { format!("{ctx} ({:?})", e.code()) } else { format!("{ctx} : {m}") }
    }

    fn pack(a: u32, b: u32) -> u64 {
        ((a as u64) << 32) | b as u64
    }

    pub fn run(opts: &RecOptions, ctl: &Arc<RecCtl>) -> Result<(), String> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let mf = match mf() {
                Ok(m) => m,
                Err(e) => {
                    CoUninitialize();
                    return Err(e);
                }
            };
            if let Err(e) = (mf.startup)(MF_VERSION, MFSTARTUP_FULL).ok() {
                CoUninitialize();
                return Err(err("Media Foundation indisponible", e));
            }
            let hk = RegisterHotKey(None, 0xA9, MOD_NOREPEAT, VK_F9.0 as u32).is_ok();
            ctl.hotkey.store(hk, Ordering::Relaxed);
            let r = record(opts, ctl);
            if hk {
                let _ = UnregisterHotKey(None, 0xA9);
            }
            let _ = (mf.shutdown)();
            CoUninitialize();
            r
        }
    }

    /// Le micro tourne dans son propre thread et envoie des blocs PCM 16 bits mono 48 kHz.
    struct Mic {
        rx: mpsc::Receiver<Vec<i16>>,
        run: Arc<AtomicBool>,
        join: std::thread::JoinHandle<()>,
    }

    fn start_mic(ctl: Arc<RecCtl>, writing: Arc<AtomicBool>) -> Result<Mic, String> {
        let (tx, rx) = mpsc::channel::<Vec<i16>>();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
        let run = Arc::new(AtomicBool::new(true));
        let run2 = run.clone();
        let join = std::thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let init = (|| -> windows::core::Result<(IAudioClient, IAudioCaptureClient)> {
                let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let dev = en.GetDefaultAudioEndpoint(eCapture, eConsole)?;
                let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
                let fmt = WAVEFORMATEX {
                    wFormatTag: WAVE_FORMAT_PCM as u16,
                    nChannels: 1,
                    nSamplesPerSec: RATE,
                    nAvgBytesPerSec: RATE * 2,
                    nBlockAlign: 2,
                    wBitsPerSample: 16,
                    cbSize: 0,
                };
                // Windows convertit lui-même le format du micro (fréquence, canaux).
                client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                    2_000_000,
                    0,
                    &fmt,
                    None,
                )?;
                let cap: IAudioCaptureClient = client.GetService()?;
                client.Start()?;
                Ok((client, cap))
            })();
            let (client, cap) = match init {
                Ok(v) => {
                    let _ = ready_tx.send(Ok(()));
                    v
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(err("micro indisponible", e)));
                    CoUninitialize();
                    return;
                }
            };
            while run2.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(10));
                loop {
                    let n = match cap.GetNextPacketSize() {
                        Ok(n) => n,
                        Err(_) => break,
                    };
                    if n == 0 {
                        break;
                    }
                    let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
                    if cap.GetBuffer(&mut data, &mut frames, &mut flags, None, None).is_err() {
                        break;
                    }
                    let block: Vec<i16> = if flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data.is_null() {
                        vec![0; frames as usize]
                    } else {
                        std::slice::from_raw_parts(data as *const i16, frames as usize).to_vec()
                    };
                    let _ = cap.ReleaseBuffer(frames);
                    let peak = block.iter().map(|s| s.unsigned_abs() as u32).max().unwrap_or(0);
                    ctl.level.store(peak * 1000 / 32768, Ordering::Relaxed);
                    if writing.load(Ordering::Relaxed) && !ctl.paused.load(Ordering::Relaxed) {
                        let _ = tx.send(block);
                    }
                }
            }
            let _ = client.Stop();
            CoUninitialize();
        });
        match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(())) => Ok(Mic { rx, run, join }),
            Ok(Err(e)) => Err(e),
            Err(_) => {
                run.store(false, Ordering::Relaxed);
                Err("le micro ne répond pas".into())
            }
        }
    }

    unsafe fn video_type(sub: &windows::core::GUID, w: u32, h: u32, bitrate: Option<u32>) -> windows::core::Result<IMFMediaType> {
        unsafe {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, sub)?;
            t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            t.SetUINT64(&MF_MT_FRAME_SIZE, pack(w, h))?;
            t.SetUINT64(&MF_MT_FRAME_RATE, pack(FPS, 1))?;
            t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
            if let Some(b) = bitrate {
                t.SetUINT32(&MF_MT_AVG_BITRATE, b)?;
                t.SetUINT32(&MF_MT_MPEG2_PROFILE, 77)?; // H.264 Main
            } else {
                t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
                t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
                t.SetUINT32(&MF_MT_DEFAULT_STRIDE, w)?;
            }
            Ok(t)
        }
    }

    unsafe fn audio_type(aac: bool) -> windows::core::Result<IMFMediaType> {
        unsafe {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            t.SetGUID(&MF_MT_SUBTYPE, if aac { &MFAudioFormat_AAC } else { &MFAudioFormat_PCM })?;
            t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
            t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 1)?;
            if aac {
                t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 16_000)?; // 128 kbit/s
            } else {
                t.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 2)?;
                t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 2)?;
            }
            Ok(t)
        }
    }

    unsafe fn write(writer: &IMFSinkWriter, stream: u32, bytes: &[u8], time: i64, dur: i64) -> windows::core::Result<()> {
        unsafe {
            let buf = MFCreateMemoryBuffer(bytes.len() as u32)?;
            let mut p = std::ptr::null_mut();
            buf.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
            buf.Unlock()?;
            buf.SetCurrentLength(bytes.len() as u32)?;
            let s = MFCreateSample()?;
            s.AddBuffer(&buf)?;
            s.SetSampleTime(time)?;
            s.SetSampleDuration(dur)?;
            writer.WriteSample(stream, &s)
        }
    }

    /// Capture de la zone (GDI) avec le pointeur de la souris dessiné dessus.
    struct Grabber {
        screen: HDC,
        mem: HDC,
        bmp: HBITMAP,
        old: HGDIOBJ,
        src: [i32; 4],
        w: i32,
        h: i32,
        scale: f64,
        cursor: (isize, i32, i32),
        bgra: Vec<u8>,
    }

    impl Grabber {
        unsafe fn new(src: [i32; 4], w: i32, h: i32) -> Result<Self, String> {
            unsafe {
                let screen = GetDC(None);
                if screen.is_invalid() {
                    return Err("accès à l'écran refusé".into());
                }
                let mem = CreateCompatibleDC(Some(screen));
                let bmp = CreateCompatibleBitmap(screen, w, h);
                let old = SelectObject(mem, HGDIOBJ(bmp.0));
                let scale = w as f64 / src[2] as f64;
                if w != src[2] || h != src[3] {
                    SetStretchBltMode(mem, HALFTONE);
                    let _ = SetBrushOrgEx(mem, 0, 0, None);
                }
                Ok(Grabber { screen, mem, bmp, old, src, w, h, scale, cursor: (0, 0, 0), bgra: vec![0; (w * h * 4) as usize] })
            }
        }

        unsafe fn grab(&mut self, ctl: &RecCtl) -> bool {
            unsafe {
                if ctl.follow.load(Ordering::Relaxed) {
                    self.src[0] = ctl.origin[0].load(Ordering::Relaxed);
                    self.src[1] = ctl.origin[1].load(Ordering::Relaxed);
                }
                let [sx, sy, sw, sh] = self.src;
                let ok = if self.w == sw && self.h == sh {
                    BitBlt(self.mem, 0, 0, self.w, self.h, Some(self.screen), sx, sy, SRCCOPY).is_ok()
                } else {
                    StretchBlt(self.mem, 0, 0, self.w, self.h, Some(self.screen), sx, sy, sw, sh, SRCCOPY).as_bool()
                };
                if !ok {
                    return false;
                }
                // pointeur de la souris
                let mut ci = CURSORINFO { cbSize: std::mem::size_of::<CURSORINFO>() as u32, ..Default::default() };
                if GetCursorInfo(&mut ci).is_ok() && ci.flags.0 & CURSOR_SHOWING.0 != 0 && !ci.hCursor.is_invalid() {
                    let key = ci.hCursor.0 as isize;
                    if self.cursor.0 != key {
                        let mut ii = ICONINFO::default();
                        if GetIconInfo(HICON(ci.hCursor.0), &mut ii).is_ok() {
                            self.cursor = (key, ii.xHotspot as i32, ii.yHotspot as i32);
                            if !ii.hbmMask.is_invalid() {
                                let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
                            }
                            if !ii.hbmColor.is_invalid() {
                                let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0));
                            }
                        }
                    }
                    let POINT { x, y } = ci.ptScreenPos;
                    let cx = ((x - sx) as f64 * self.scale) as i32 - self.cursor.1;
                    let cy = ((y - sy) as f64 * self.scale) as i32 - self.cursor.2;
                    let _ = DrawIconEx(self.mem, cx, cy, HICON(ci.hCursor.0), 0, 0, 0, None, DI_NORMAL);
                }
                let mut bi = BITMAPINFO::default();
                bi.bmiHeader = BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: self.w,
                    biHeight: -self.h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                };
                GetDIBits(self.mem, self.bmp, 0, self.h as u32, Some(self.bgra.as_mut_ptr() as *mut core::ffi::c_void), &mut bi, DIB_RGB_COLORS) != 0
            }
        }
    }

    impl Drop for Grabber {
        fn drop(&mut self) {
            unsafe {
                SelectObject(self.mem, self.old);
                let _ = DeleteObject(HGDIOBJ(self.bmp.0));
                let _ = DeleteDC(self.mem);
                ReleaseDC(None, self.screen);
            }
        }
    }

    unsafe fn record(opts: &RecOptions, ctl: &Arc<RecCtl>) -> Result<(), String> {
        unsafe {
            let [_, _, sw, sh] = opts.rect;
            if sw < 16 || sh < 16 {
                return Err("zone trop petite".into());
            }
            // H.264 : dimensions paires, 4K maximum
            let s = (3840.0 / sw as f64).min(2160.0 / sh as f64).min(1.0);
            let w = (((sw as f64 * s) as i32) & !1).max(16);
            let h = (((sh as f64 * s) as i32) & !1).max(16);
            let src = if s < 1.0 { opts.rect } else { [opts.rect[0], opts.rect[1], w, h] };
            let bitrate = ((w as f64 * h as f64 * FPS as f64 * 0.12) as u32).clamp(1_500_000, 16_000_000);

            let writing = Arc::new(AtomicBool::new(false));
            let mut mic = if opts.mic {
                match start_mic(ctl.clone(), writing.clone()) {
                    Ok(m) => Some(m),
                    Err(_) => {
                        ctl.mic.store(2, Ordering::Relaxed);
                        None
                    }
                }
            } else {
                None
            };

            let mf = mf()?;
            let attrs: IMFAttributes = out(|p| (mf.create_attributes)(p, 2)).map_err(|e| err("Media Foundation", e))?;
            let _ = attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4);
            let path = HSTRING::from(opts.path.as_os_str());
            let writer: IMFSinkWriter = out(|p| (mf.create_sink_writer)(PCWSTR(path.as_ptr()), std::ptr::null_mut(), attrs.as_raw(), p))
                .map_err(|e| err("impossible de créer le fichier vidéo", e))?;

            let vs = (|| -> windows::core::Result<u32> {
                let out = video_type(&MFVideoFormat_H264, w as u32, h as u32, Some(bitrate))?;
                let vs = writer.AddStream(&out)?;
                let inp = video_type(&MFVideoFormat_NV12, w as u32, h as u32, None)?;
                writer.SetInputMediaType(vs, &inp, None)?;
                Ok(vs)
            })()
            .map_err(|e| err("encodeur vidéo H.264 indisponible", e))?;

            let mut audio_stream = None;
            if mic.is_some() {
                let r = (|| -> windows::core::Result<u32> {
                    let a = writer.AddStream(&audio_type(true)?)?;
                    writer.SetInputMediaType(a, &audio_type(false)?, None)?;
                    Ok(a)
                })();
                match r {
                    Ok(a) => audio_stream = Some(a),
                    Err(_) => {
                        if let Some(m) = mic.take() {
                            m.run.store(false, Ordering::Relaxed);
                            let _ = m.join.join();
                        }
                        ctl.mic.store(2, Ordering::Relaxed);
                    }
                }
            }
            if audio_stream.is_some() {
                ctl.mic.store(1, Ordering::Relaxed);
            }
            writer.BeginWriting().map_err(|e| err("démarrage de l'encodage", e))?;

            let mut grab = Grabber::new(src, w, h)?;
            let mut nv12 = Vec::new();
            let period = Duration::from_secs_f64(1.0 / FPS as f64);
            let frame_dur = HNS / FPS as i64;
            let mut recorded = Duration::ZERO; // temps enregistré (hors pauses)
            let mut last = Instant::now();
            let mut next = Instant::now();
            let mut audio_samples: i64 = 0;
            let mut last_ts: i64 = -1;
            let mut wrote_frame = false;
            writing.store(true, Ordering::Relaxed);
            ctl.running.store(true, Ordering::Relaxed);
            let mut result = Ok(());

            loop {
                // F9 (raccourci global) = arrêter
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE).as_bool() {
                    if msg.message == WM_HOTKEY {
                        let _ = ctl.stop.compare_exchange(0, 1, Ordering::Relaxed, Ordering::Relaxed);
                    }
                }
                if ctl.stopping() != 0 {
                    if !wrote_frame {
                        result = Err("aucune image n'a pu être capturée".to_string());
                    }
                    break;
                }
                let now = Instant::now();
                let paused = ctl.paused.load(Ordering::Relaxed) && wrote_frame;
                if !paused {
                    recorded += now - last;
                }
                last = now;
                ctl.millis.store(recorded.as_millis() as u64, Ordering::Relaxed);

                if !paused && now >= next {
                    let ts = (recorded.as_secs_f64() * HNS as f64) as i64;
                    let ts = ts.max(last_ts + 1);
                    if grab.grab(ctl) {
                        super::bgra_to_nv12(&grab.bgra, w as usize, h as usize, &mut nv12);
                        if let Err(e) = write(&writer, vs, &nv12, ts, frame_dur) {
                            result = Err(err("écriture de la vidéo", e));
                            break;
                        }
                        last_ts = ts;
                        wrote_frame = true;
                    }
                    next += period;
                    if next < now {
                        next = now + period; // retard : on saute des images
                    }
                }
                // voix
                if let (Some(m), Some(a)) = (&mic, audio_stream) {
                    while let Ok(block) = m.rx.try_recv() {
                        let bytes: Vec<u8> = block.iter().flat_map(|s| s.to_le_bytes()).collect();
                        let t = audio_samples * HNS / RATE as i64;
                        let d = block.len() as i64 * HNS / RATE as i64;
                        audio_samples += block.len() as i64;
                        if write(&writer, a, &bytes, t, d).is_err() {
                            break;
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(4));
            }

            writing.store(false, Ordering::Relaxed);
            if let Some(m) = mic.take() {
                m.run.store(false, Ordering::Relaxed);
                let _ = m.join.join();
                if let Some(a) = audio_stream {
                    while let Ok(block) = m.rx.try_recv() {
                        let bytes: Vec<u8> = block.iter().flat_map(|s| s.to_le_bytes()).collect();
                        let t = audio_samples * HNS / RATE as i64;
                        let d = block.len() as i64 * HNS / RATE as i64;
                        audio_samples += block.len() as i64;
                        let _ = write(&writer, a, &bytes, t, d);
                    }
                }
            }
            drop(grab);
            if result.is_err() {
                return result;
            }
            let fin = writer.Finalize();
            fin.map_err(|e| err("finalisation de la vidéo", e))?;
            Ok(())
        }
    }
}

// ====================================================================== hors Windows (tests)

#[cfg(not(windows))]
mod imp {
    use super::*;
    use std::time::{Duration, Instant};

    /// Simulation pour tester l'interface sous Linux : compte le temps et crée un petit fichier.
    pub fn run(opts: &RecOptions, ctl: &Arc<RecCtl>) -> Result<(), String> {
        if std::env::var_os("ARDOISE_FAKE_REC").is_none() {
            return Err("enregistrement vidéo disponible uniquement sous Windows".into());
        }
        ctl.mic.store(if opts.mic { 1 } else { 0 }, Ordering::Relaxed);
        ctl.running.store(true, Ordering::Relaxed);
        let mut recorded = Duration::ZERO;
        let mut last = Instant::now();
        let mut k = 0u32;
        while ctl.stopping() == 0 {
            std::thread::sleep(Duration::from_millis(30));
            let now = Instant::now();
            if !ctl.paused.load(Ordering::Relaxed) {
                recorded += now - last;
            }
            last = now;
            k = k.wrapping_add(37);
            ctl.level.store(k % 700, Ordering::Relaxed);
            ctl.millis.store(recorded.as_millis() as u64, Ordering::Relaxed);
        }
        eprintln!("FAKE_REC rect={:?} origin=({}, {})", opts.rect, ctl.origin[0].load(Ordering::Relaxed), ctl.origin[1].load(Ordering::Relaxed));
        std::fs::write(&opts.path, b"fake mp4").map_err(|e| e.to_string())
    }
}
