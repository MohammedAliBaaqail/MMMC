use crossbeam_channel::{unbounded, Sender};
use std::sync::OnceLock;
use std::thread;

static VOICE_TX: OnceLock<Sender<String>> = OnceLock::new();

/// Non-blocking human voice prompt using Windows' built-in SAPI (`ISpVoice`).
/// Immediately interrupts any in-progress prompt (`SPF_PURGEBEFORESPEAK`) so fast
/// step transitions never queue stale speech.
pub fn speak(text: &str) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }
    let tx = VOICE_TX.get_or_init(|| {
        let (tx, rx) = unbounded::<String>();
        let _ = thread::Builder::new()
            .name("mmmc-voice".to_string())
            .spawn(move || {
                #[cfg(windows)]
                run_sapi_worker(rx);
                #[cfg(not(windows))]
                {
                    let _ = rx;
                }
            });
        tx
    });
    let _ = tx.send(trimmed.to_string());
}

#[cfg(windows)]
fn run_sapi_worker(rx: crossbeam_channel::Receiver<String>) {
    use windows::core::PCWSTR;
    use windows::Win32::Media::Speech::{
        ISpVoice, SpVoice, SPF_ASYNC, SPF_IS_NOT_XML, SPF_PURGEBEFORESPEAK,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };

    unsafe {
        let com_ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let voice: Option<ISpVoice> = CoCreateInstance(&SpVoice, None, CLSCTX_ALL).ok();
        if let Some(ref v) = voice {
            // Slightly brisk speaking rate (-10..=10, 0 = normal) and clear volume (0..=100)
            let _ = v.SetRate(2);
            let _ = v.SetVolume(95);
        }

        while let Ok(mut phrase) = rx.recv() {
            // Coalesce rapid updates so only the latest step is spoken
            while let Ok(newer) = rx.try_recv() {
                phrase = newer;
            }
            if let Some(ref v) = voice {
                let wide: Vec<u16> = phrase.encode_utf16().chain(std::iter::once(0)).collect();
                let flags = (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0 | SPF_IS_NOT_XML.0) as u32;
                let _ = v.Speak(PCWSTR(wide.as_ptr()), flags, None);
            }
        }

        drop(voice);
        if com_ok {
            CoUninitialize();
        }
    }
}
