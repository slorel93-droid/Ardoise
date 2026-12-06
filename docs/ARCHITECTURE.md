# Ardoise: una base di codice, due versioni (.exe e .apk)

Questo documento descrive come la stessa app Rust/egui produce sia l'eseguibile
Windows sia l'APK per tablet Android, e cosa manca per la build Android.

## Requisiti

**Funzionali.** Le due versioni hanno la stessa lavagna infinita, gli stessi
strumenti, lo stesso formato `.ardoise` (zip: JSON + immagini) e la stessa
interfaccia. Un file creato su Windows si apre sul tablet e viceversa.

**Non funzionali.**
- Su tablet ogni controllo deve essere usabile col dito (bersagli da 44 px) e
  i gesti devono essere quelli attesi: pizzico per zoomare, due dita per
  spostarsi, pressione lunga per il menu.
- Su Windows non deve cambiare nulla per chi usa il mouse.
- Niente doppio codice dell'interfaccia: una sola UI che si adatta.

**Vincoli.** Una persona sviluppa il progetto. Lo stack resta Rust + egui/eframe
0.38. La build Windows attuale resta quella di riferimento.

## Struttura

```
                 ┌───────────────────────────────────────────┐
                 │  lib.rs  (crate `ardoise`)                │
                 │  run(options) · native_options()          │
                 └───────────────┬───────────────────────────┘
          ┌──────────────────────┼─────────────────────────┐
   main.rs (Windows)       android_main (da fare)      (altre piattaforme)
   exe, istanza unica      cdylib → APK

 ── Core condiviso (nessuna API di sistema) ───────────────────────────────
  model.rs      elementi, stili, serializzazione .ardoise
  app.rs        stato, azioni, undo/redo, onglets, impostazioni
  canvas.rs     disegno e input sulla lavagna (mouse e dita)
  ui.rs         barre, pannelli, menu, finestre
  tabs.rs       schermata iniziale e onglets
  layers.rs, table.rs, stencils.rs, render.rs, laser.rs
  layout.rs     ◀ NUOVO: formato (desktop/tablet/telefono) e modalità tattile

 ── Livello piattaforma ───────────────────────────────────────────────────
  platform.rs   dialoghi file, conferme, stampa, anteprime PDF, cattura
                schermo, OCR, cartella dati. Implementazione Windows +
                stub `cfg(not(windows))`. Android si aggiunge qui.
  video.rs      registrazione MP4 (Media Foundation, solo Windows)
  shot.rs       cattura schermo / video (usa platform.rs)
```

La regola: **nessun modulo del core chiama API di sistema direttamente**. Tutto
ciò che dipende dalla piattaforma passa da `platform.rs` (o da un futuro
`platform/android.rs`), con la stessa firma su ogni sistema.

## Layout adattivo (layout.rs)

Due assi indipendenti:

| Asse | Valori | Deciso da |
|---|---|---|
| Formato | `Desktop` (≥ 1100 px), `Tablet` (640–1100), `Phone` (< 640) | larghezza della finestra, a ogni frame |
| Densità | mouse / tattile | Android: sempre tattile. Windows: si attiva al primo tocco, ed è regolabile in Affichage → « Mode tactile » |

```
Desktop                          Tablet                        Telefono
┌──┬──────┬──────────┬──────┐    ┌──┬──────────────────────┐   ┌──┬──────────┐
│▣ │Formes│ lavagna  │Propr.│    │▣ │ lavagna  ┌─────────┐ │   │▣ │ lavagna ⊕│
│▣ │(anc.)│          │(anc.)│    │▣ │┌──────┐  │Propr.   │ │   │▣ │          │
│▣ │      │          │      │    │▣ ││Formes│  │(flott., │ │   │▣ ├──────────┤
│+ │      │ ⊕zoom ▭map│      │    │+ │└──────┘  │ ripieg.)│ │   │+ │Propr.    │
└──┴──────┴──────────┴──────┘    └──┴──────────────────────┘   └──┴(volet)───┘
```

- Desktop: pannelli ancorati; il pannello Proprietà è sempre visibile, così la
  lavagna non cambia larghezza quando si seleziona qualcosa.
- Tablet: Formes e Proprietà galleggiano sopra la lavagna e si chiudono o
  ripiegano; la lavagna mantiene sempre tutta la larghezza.
- Telefono: Proprietà diventa un volet in basso; zoom in alto a destra;
  niente mini-mappa.
- Tattile: `interact_size` 44 px, campioni colore 34 px, maniglie con presa di
  22 px, onglets alti 44 px con la × sempre visibile.

Ogni dimensione che dipende dal dito passa da `layout::target()`,
`layout::is_touch()`, `layout::handle_hit()`: per cambiare le misure si tocca
un solo file.

**Gesti** (funzionano già su Windows con touchscreen, e su Android tramite
winit): pizzico → zoom (già gestito dalla lavagna), due dita → spostamento
(`touch_gestures` in ui.rs, che annulla l'eventuale tratto iniziato dal primo
dito), pressione lunga → menu contestuale (`context_menu` in canvas.rs).

## Integrazione Android (lavoro del thread APK)

### Punto d'ingresso

```rust
// lib.rs
#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    let mut options = native_options();
    options.android_app = Some(app);
    let _ = run(options);
}
```

`Cargo.toml`:
- `[lib] crate-type = ["cdylib", "rlib"]` (cdylib solo per Android: si può
  limitare con un profilo o una feature per non produrre una DLL su Windows);
- eframe: aggiungere la feature `android-native-activity`;
- spostare `arboard`, `open`, `calamine` se necessario sotto
  `[target.'cfg(not(target_os = "android"))'.dependencies]`.

### Cosa cambia per piattaforma

| Funzione | Windows | Android (proposta) | Priorità |
|---|---|---|---|
| Cartella dati (`data_dir`) | `%APPDATA%\Ardoise` | `AndroidApp::internal_data_path()` | indispensabile |
| Apri / salva `.ardoise` | `rfd` | Storage Access Framework (intent `OPEN_DOCUMENT` / `CREATE_DOCUMENT`) via JNI | indispensabile |
| Inserisci immagine | `rfd` | selettore foto Android (intent) via JNI | indispensabile |
| Appunti | `arboard` | `ClipboardManager` via JNI, oppure solo testo all'inizio | utile |
| Conferma / chiedi di salvare | MessageBox | finestra egui (già nello stile dell'app) | indispensabile |
| Istanza unica | file di lock | non serve (Android gestisce un'istanza) | — |
| Anteprima PDF | `Windows.Data.Pdf` | `android.graphics.pdf.PdfRenderer` via JNI | dopo |
| Miniature file | shell Windows | icona generica | dopo |
| Stampa | API Windows | `PrintManager` oppure esporta PNG e condividi | dopo |
| Cattura schermo, OCR, video | API Windows | nascondere i comandi | escluso dalla v1 |

Le voci « nascondere » devono sparire dall'interfaccia, non restare come
pulsanti morti: aggiungere in `platform.rs` funzioni come
`platform::supports_screen_capture()` e leggerle nel menu « + Insérer ».

### Build

- Strumenti: `cargo-apk` (semplice) oppure `xbuild`; NDK + SDK Android.
- Target: `aarch64-linux-android` (tablet moderni), opzionale `armv7`.
- Font: su Android Segoe UI non esiste; `setup_fonts` usa già i font di egui
  come ripiego. Per un aspetto identico alle due versioni conviene includere
  un font libero (es. Noto Sans) nell'eseguibile.
- CI: una GitHub Action che produce sia l'exe (target `x86_64-pc-windows-msvc`)
  sia l'APK, a ogni tag.

## Scelte e alternative

| Scelta | Perché | Costo |
|---|---|---|
| Restare su egui per Android | stesso codice UI, zero riscrittura | look meno « nativo » Android; dialoghi di sistema via JNI |
| Una UI adattiva invece di due UI | una sola cosa da mantenere | ogni nuovo pannello va pensato in 3 formati |
| Densità separata dal formato | un PC con touchscreen ha bisogno di target grandi, un tablet con mouse no | un'impostazione in più |
| Pannelli flottanti su tablet | la lavagna non si restringe mai | coprono una parte del disegno (si ripiegano) |
| Funzioni Windows nascoste su Android | v1 più veloce | la v1 tablet non ha cattura/OCR/video |

## Da rivedere più avanti

- Spostare `platform.rs` in `platform/{mod,windows,android,stub}.rs` quando
  arriva il codice Android, per non avere un file con tre implementazioni.
- Salvataggio automatico più frequente su Android: il sistema può chiudere
  l'app in background (`on_exit` non è garantito).
- Penna/stilo: pressione e palm rejection (egui riceve `force` dai tocchi).
- Il pannello Calques (F7) resta ancorato a destra anche su tablet: da rendere
  flottante come gli altri.
