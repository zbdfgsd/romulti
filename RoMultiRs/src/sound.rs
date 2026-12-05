use std::sync::Mutex;

#[cfg(windows)]
use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

const SR: u32 = 44100;

// Master loudness applied after peak normalization, so the final sound peaks
// at ~0.26 of full scale — soft and unobtrusive (default volume 0.25–0.4).
const MASTER: f32 = 0.32;
// Sounds are peak-normalized to this level before the master volume is applied.
const PEAK_TARGET: f32 = 0.80;
// Global fades: no clicks on start/finish (spec: fade-in 3–8 ms, fade-out 15–40 ms).
const FADE_IN_MS: f32 = 5.0;
const FADE_OUT_MS: f32 = 24.0;

#[derive(Clone, Copy, PartialEq)]
pub enum Sfx {
    Click = 0,
    Launch = 1,
    Stop = 2,
    Add = 3,
    Remove = 4,
    Theme = 5,
    Error = 6,
}

impl From<i32> for Sfx {
    fn from(v: i32) -> Self {
        match v {
            1 => Sfx::Launch,
            2 => Sfx::Stop,
            3 => Sfx::Add,
            4 => Sfx::Remove,
            5 => Sfx::Theme,
            6 => Sfx::Error,
            _ => Sfx::Click,
        }
    }
}

// Note tables: (frequency Hz, duration ms, gain). Every style is its own short
// melody (60–200 ms of note time) built from a clean sine plus a quiet 2nd
// harmonic — no noise layers, no FM, no metallic overtones.
fn notes(sfx: Sfx) -> &'static [(f32, f32, f32)] {
    match sfx {
        // Short soft tick for buttons and navigation.
        Sfx::Click => &[(980.0, 70.0, 0.85)],
        // Light airy ping for hover/test and theme switching.
        Sfx::Theme => &[(1244.5, 105.0, 0.75)],
        // Rising two-note "account launched" motif (C5 → E5).
        Sfx::Launch => &[(523.25, 80.0, 0.80), (659.25, 100.0, 0.85)],
        // Upbeat two-note "success" motif (E5 → B5).
        Sfx::Add => &[(659.25, 80.0, 0.80), (987.77, 100.0, 0.85)],
        // Descending two-note "removed" motif (B4 → G4).
        Sfx::Remove => &[(493.88, 75.0, 0.72), (392.0, 100.0, 0.66)],
        // Warm low pair for shutdown (G4 → E♭4).
        Sfx::Stop => &[(392.0, 90.0, 0.72), (311.13, 110.0, 0.68)],
        // Soft low double pulse for errors (B♭3 → F♯3).
        Sfx::Error => &[(233.08, 70.0, 0.85), (185.0, 110.0, 0.80)],
    }
}

struct Voicing {
    pitch_mul: f32,
    attack: f32,  // seconds, smooth raised-cosine attack
    decay: f32,   // exponential decay rate (1/s)
    tail: f32,    // seconds of ring-out after the note body
    lowpass: f32, // two-pole lowpass cutoff, Hz
    h2: f32,      // 2nd harmonic coefficient (kept <= 0.22)
}

// Sound packs (settings.sound_pack): 0 SILK, 1 CRISP, 2 DEEP, 3 AIRY.
// Every pack stays soft — they differ in pitch and character, not in harshness.
fn voicing(pack: i64) -> Voicing {
    match pack {
        1 => Voicing { pitch_mul: 1.18, attack: 0.004, decay: 9.0, tail: 0.11, lowpass: 5600.0, h2: 0.15 },
        2 => Voicing { pitch_mul: 0.72, attack: 0.006, decay: 6.0, tail: 0.20, lowpass: 3600.0, h2: 0.16 },
        3 => Voicing { pitch_mul: 1.36, attack: 0.007, decay: 8.0, tail: 0.16, lowpass: 5200.0, h2: 0.22 },
        _ => Voicing { pitch_mul: 1.00, attack: 0.005, decay: 7.5, tail: 0.14, lowpass: 4800.0, h2: 0.18 },
    }
}

fn render_note(freq: f32, dur_ms: f32, gain: f32, vp: &Voicing, out: &mut [f32], offset: usize) {
    let len = ((dur_ms * 0.001 + vp.tail) * SR as f32) as usize;
    let step = 2.0 * std::f32::consts::PI * freq / SR as f32;
    let mut phase = 0.0f32;
    for i in 0..len {
        let idx = offset + i;
        if idx >= out.len() {
            break;
        }
        let t = i as f32 / SR as f32;
        let env = (-t * vp.decay).exp();
        if env < 0.0006 {
            break;
        }
        let atk = if t < vp.attack {
            let x = t / vp.attack;
            x * x * (3.0 - 2.0 * x)
        } else {
            1.0
        };
        phase += step;
        let v = phase.sin() + vp.h2 * (2.0 * phase).sin();
        out[idx] += v * env * atk * gain;
    }
}

fn finish(buf: &mut [f32], vp: &Voicing) {
    // Light two-pole lowpass (two cascaded one-pole sections) to keep the
    // spectrum smooth and free of sparkle.
    let a = 1.0 - (-2.0 * std::f32::consts::PI * vp.lowpass / SR as f32).exp();
    let mut s1 = 0.0f32;
    let mut s2 = 0.0f32;
    for v in buf.iter_mut() {
        s1 += a * (*v - s1);
        s2 += a * (s1 - s2);
        *v = s2;
    }

    // Global fade-in/fade-out guarantees a click-free start and finish even
    // where notes overlap or tails are cut short.
    let n = buf.len();
    let fade_in = ((FADE_IN_MS * 0.001 * SR as f32) as usize).min(n);
    let fade_out = ((FADE_OUT_MS * 0.001 * SR as f32) as usize).min(n);
    for (j, v) in buf.iter_mut().enumerate() {
        if j < fade_in {
            *v *= j as f32 / fade_in as f32;
        }
        let rem = n - j;
        if rem < fade_out {
            *v *= rem as f32 / fade_out as f32;
        }
    }

    // Peak normalization with a soft-knee limiter (transparent below 0.75),
    // then master volume — the final peak lands around 0.25 of full scale.
    let peak = buf.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if peak > 0.0001 {
        let norm = PEAK_TARGET / peak;
        for v in buf.iter_mut() {
            let x = *v * norm;
            let over = (x.abs() - 0.75).max(0.0);
            let shaped = x / (1.0 + 0.35 * over);
            *v = shaped.clamp(-1.0, 1.0) * MASTER;
        }
    }
}

fn synth(sfx: Sfx, pack: i64) -> Vec<u8> {
    let vp = voicing(pack);
    let notes = notes(sfx);
    let total_ms: f32 = notes.iter().map(|(_, ms, _)| *ms).sum::<f32>() + vp.tail * 1000.0 + 40.0;
    let mut buf = vec![0.0f32; ((SR as f32 * total_ms * 0.001) as usize).max(1)];
    let mut offset = 0usize;
    for (freq, ms, gain) in notes {
        render_note(freq * vp.pitch_mul, *ms, *gain, &vp, &mut buf, offset);
        offset += (*ms * 0.001 * SR as f32) as usize;
    }
    finish(&mut buf, &vp);
    let pcm: Vec<i16> = buf
        .iter()
        .map(|v| (v.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16)
        .collect();
    wav_bytes(&pcm)
}

fn wav_bytes(pcm: &[i16]) -> Vec<u8> {
    let data_len = (pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&SR.to_le_bytes());
    out.extend_from_slice(&(SR * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in pcm {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

// Rendered WAV blobs are leaked into 'static storage on purpose: PlaySoundW
// with SND_ASYNC keeps reading the buffer after play() returns, so the memory
// must outlive the call. Re-configuring a pack leaks only a few KiB and
// guarantees the pointer can never dangle.
static PACKS: Mutex<([Option<&'static [u8]>; 7], bool)> = Mutex::new(([None; 7], false));

pub fn configure(pack: i64, enabled: bool) {
    let mut arr: [Option<&'static [u8]>; 7] = [None; 7];
    for i in 0..7i32 {
        let rendered: Vec<u8> = synth(Sfx::from(i), pack);
        arr[i as usize] = Some(Box::leak(rendered.into_boxed_slice()));
    }
    if let Ok(mut state) = PACKS.lock() {
        *state = (arr, enabled);
    }
}

pub fn set_enabled(enabled: bool) {
    if let Ok(mut state) = PACKS.lock() {
        state.1 = enabled;
    }
}

pub fn play(sfx: Sfx) {
    let bytes: &'static [u8] = {
        let Ok(state) = PACKS.lock() else { return };
        let (arr, enabled) = &*state;
        if !*enabled {
            return;
        }
        match arr.get(sfx as usize) {
            Some(Some(bytes)) => *bytes,
            _ => return,
        }
    };
    #[cfg(windows)]
    unsafe {
        PlaySoundW(
            bytes.as_ptr() as windows_sys::core::PCWSTR,
            std::ptr::null_mut(),
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        );
    }
    #[cfg(not(windows))]
    let _ = bytes;
}
