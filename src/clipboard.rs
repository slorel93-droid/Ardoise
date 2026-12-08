//! Presse-papiers du système.
//! Windows / Linux : arboard. Android : `ClipboardManager` via JNI (texte seulement),
//! avec une copie locale de secours pour copier-coller à l'intérieur d'Ardoise.

#[cfg(not(target_os = "android"))]
pub use arboard::{Clipboard, ImageData};

#[cfg(target_os = "android")]
pub use android::{Clipboard, ImageData};

#[cfg(target_os = "android")]
mod android {
    use jni::objects::{JObject, JString, JValue};
    use jni::JNIEnv;
    use std::borrow::Cow;
    use std::path::PathBuf;
    use std::sync::Mutex;

    /// Dernier texte copié : sert si l'accès au presse-papiers Android échoue.
    static LOCAL: Mutex<Option<String>> = Mutex::new(None);

    #[derive(Debug)]
    pub struct Error(#[allow(dead_code)] String);

    impl<E: std::fmt::Display> From<E> for Error {
        fn from(e: E) -> Self {
            Error(e.to_string())
        }
    }

    pub struct ImageData<'a> {
        pub width: usize,
        pub height: usize,
        pub bytes: Cow<'a, [u8]>,
    }

    pub struct Get;

    impl Get {
        pub fn file_list(self) -> Result<Vec<PathBuf>, Error> {
            Err(Error("liste de fichiers non disponible sur Android".into()))
        }
    }

    pub struct Clipboard;

    impl Clipboard {
        pub fn new() -> Result<Self, Error> {
            Ok(Clipboard)
        }

        pub fn get(&mut self) -> Get {
            Get
        }

        pub fn get_image(&mut self) -> Result<ImageData<'static>, Error> {
            Err(Error("image non disponible sur Android".into()))
        }

        pub fn set_image(&mut self, _img: ImageData) -> Result<(), Error> {
            Err(Error("image non disponible sur Android".into()))
        }

        pub fn get_text(&mut self) -> Result<String, Error> {
            match with_manager(|env, ctx, cm| {
                let clip = env.call_method(cm, "getPrimaryClip", "()Landroid/content/ClipData;", &[])?.l()?;
                if clip.is_null() {
                    return Ok(None);
                }
                let item = env.call_method(&clip, "getItemAt", "(I)Landroid/content/ClipData$Item;", &[JValue::Int(0)])?.l()?;
                if item.is_null() {
                    return Ok(None);
                }
                let cs = env
                    .call_method(&item, "coerceToText", "(Landroid/content/Context;)Ljava/lang/CharSequence;", &[JValue::Object(ctx)])?
                    .l()?;
                if cs.is_null() {
                    return Ok(None);
                }
                let s = env.call_method(&cs, "toString", "()Ljava/lang/String;", &[])?.l()?;
                let s: String = env.get_string(&JString::from(s))?.into();
                Ok(Some(s))
            }) {
                Ok(Some(s)) => Ok(s),
                Ok(None) => Err(Error("presse-papiers vide".into())),
                Err(_) => LOCAL.lock().ok().and_then(|l| l.clone()).ok_or_else(|| Error("presse-papiers vide".into())),
            }
        }

        pub fn set_text<T: Into<String>>(&mut self, text: T) -> Result<(), Error> {
            let text: String = text.into();
            if let Ok(mut l) = LOCAL.lock() {
                *l = Some(text.clone());
            }
            with_manager(|env, _ctx, cm| {
                let label = env.new_string("Ardoise")?;
                let value = env.new_string(&text)?;
                let clip = env
                    .call_static_method(
                        "android/content/ClipData",
                        "newPlainText",
                        "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;",
                        &[JValue::Object(&label), JValue::Object(&value)],
                    )?
                    .l()?;
                env.call_method(cm, "setPrimaryClip", "(Landroid/content/ClipData;)V", &[JValue::Object(&clip)])?;
                Ok(())
            })
        }
    }

    /// Appelle `f` avec l'environnement JNI, l'activité et le `ClipboardManager`.
    fn with_manager<R>(f: impl FnOnce(&mut JNIEnv, &JObject, &JObject) -> Result<R, Error>) -> Result<R, Error> {
        let (vm, activity) = crate::platform::android_jni().ok_or_else(|| Error("JNI non initialisé".into()))?;
        // SAFETY : pointeurs fournis par android-activity, valides tant que l'application tourne.
        let vm = unsafe { jni::JavaVM::from_raw(vm as *mut jni::sys::JavaVM) }?;
        let mut env = vm.attach_current_thread()?;
        let ctx = unsafe { JObject::from_raw(activity as jni::sys::jobject) };
        let r = (|| {
            let name = env.new_string("clipboard")?;
            let cm = env
                .call_method(&ctx, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&name)])?
                .l()?;
            if cm.is_null() {
                return Err(Error("ClipboardManager introuvable".into()));
            }
            f(&mut env, &ctx, &cm)
        })();
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        r
    }
}
