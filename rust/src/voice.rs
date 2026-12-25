/// Embedded studio-quality Microsoft Ava Neural voice clips (24kHz 16-bit mono PCM WAV).
/// Played asynchronously from memory via Win32 `PlaySoundW` (`SND_MEMORY | SND_ASYNC | SND_NODEFAULT`)
/// for 0 ms latency, automatic cut-off on rapid step transitions, and 100% offline playback.

const WAV_PRESS_BUTTON: &[u8] = include_bytes!("../../assets/voice/press_button.wav");
const WAV_BSHIFT: &[u8] = include_bytes!("../../assets/voice/bshift.wav");
const WAV_HOLD_BSHIFT: &[u8] = include_bytes!("../../assets/voice/hold_bshift.wav");
const WAV_PRESS_KEY: &[u8] = include_bytes!("../../assets/voice/press_key.wav");
const WAV_SAVED: &[u8] = include_bytes!("../../assets/voice/saved.wav");
const WAV_CANCELLED: &[u8] = include_bytes!("../../assets/voice/cancelled.wav");
const WAV_PROFILE_CREATED: &[u8] = include_bytes!("../../assets/voice/profile_created.wav");
const WAV_PROFILE_EXISTS: &[u8] = include_bytes!("../../assets/voice/profile_exists.wav");
const WAV_STUDIO_SHOWN: &[u8] = include_bytes!("../../assets/voice/studio_shown.wav");
const WAV_STUDIO_HIDDEN: &[u8] = include_bytes!("../../assets/voice/studio_hidden.wav");
const WAV_APP_STOPPED: &[u8] = include_bytes!("../../assets/voice/app_stopped.wav");
const WAV_APP_ACTIVE: &[u8] = include_bytes!("../../assets/voice/app_active.wav");

fn clip_for_phrase(phrase: &str) -> Option<&'static [u8]> {
    match phrase.trim().to_ascii_lowercase().as_str() {
        "press mouse button" => Some(WAV_PRESS_BUTTON),
        "b-shift" => Some(WAV_BSHIFT),
        "hold b-shift first" => Some(WAV_HOLD_BSHIFT),
        "press key" => Some(WAV_PRESS_KEY),
        "saved" => Some(WAV_SAVED),
        "cancelled" => Some(WAV_CANCELLED),
        "profile created" => Some(WAV_PROFILE_CREATED),
        "profile exists" => Some(WAV_PROFILE_EXISTS),
        "studio opened" => Some(WAV_STUDIO_SHOWN),
        "studio hidden" => Some(WAV_STUDIO_HIDDEN),
        "app stopped" => Some(WAV_APP_STOPPED),
        "app active" => Some(WAV_APP_ACTIVE),
        _ => None,
    }
}

/// Play a natural studio human voice prompt asynchronously from embedded memory.
pub fn speak(text: &str) {
    let Some(wav) = clip_for_phrase(text) else {
        return;
    };
    #[cfg(windows)]
    play_wav_memory(wav);
    #[cfg(not(windows))]
    {
        let _ = wav;
    }
}

#[cfg(windows)]
fn play_wav_memory(wav: &'static [u8]) {
    use windows::core::PCWSTR;
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

    unsafe {
        // `wav` is `'static` (embedded in `.rodata`), so it stays valid for the full async playback.
        let _ = PlaySoundW(
            PCWSTR(wav.as_ptr() as *const u16),
            None,
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        );
    }
}
