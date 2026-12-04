use std::sync::Mutex;
use windows_sys::Win32::Media::Audio::PlaySoundW;

const SR: u32 = 44100;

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

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Soft,
    Click,
    Deep,
    Glass,
}

fn pack_kind(pack: i64) -> Kind {
    match pack {
        1 => Kind::Click,
        2 => Kind::Deep,
        3 => Kind::Glass,
        _ => Kind::Soft,
    }
}

fn notes(sfx: Sfx) -> &'static [(f32, f32, f32)] {
    match sfx {
        Sfx::Click => &[(620.0, 80.0, 0.9)],
        Sfx::Launch => &[(440.0, 90.0, 0.8), (587.33, 90.0, 0.75), (880.0, 160.0, 0.85)],
        Sfx::Stop => &[(349.23, 120.0, 0.8), (261.63, 170.0, 0.7)],
        Sfx::Add => &[(523.25, 90.0, 0.8), (783.99, 150.0, 0.85)],
        Sfx::Remove => &[(392.0, 100.0, 0.7), (311.13, 150.0, 0.65)],
        Sfx::Theme => &[(659.25, 85.0, 0.7), (830.61, 95.0, 0.7), (987.77, 170.0, 0.8)],
        Sfx::Error => &[(174.61, 170.0, 0.85), (146.83, 250.0, 0.8)],
    }
}

struct VoiceParams {
    attack: f32,
    decay: f32,
    tail: f32,
}

fn voice_params(kind: Kind) -> VoiceParams {
    match kind {
        Kind::Soft => VoiceParams { attack: 0.006, decay: 6.5, tail: 0.35 },
        Kind::Click => VoiceParams { attack: 0.0018, decay: 12.0, tail: 0.12 },
        Kind::Deep => VoiceParams { attack: 0.014, decay: 5.2, tail: 0.45 },
        Kind::Glass => VoiceParams { attack: 0.003, decay: 3.8, tail: 0.6 },
    }
}

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        ((self.0 >> 8) as f32 / (1 << 24) as f32) * 2.0 - 1.0
    }
}

fn render_note(kind: Kind, freq: f32, dur: f32, gain: f32, out: &mut [f32], offset: usize) {
    let vp = voice_params(kind);
    let len = ((dur * 0.001 + vp.tail) * SR as f32) as usize;
    let mut rng = Rng((freq as u32).wrapping_mul(2654435761).wrapping_add(offset as u32));
    let mut lp = 0.0f32;
    let mut phase = 0.0f32;
    let mut mod_phase = 0.0f32;
    for i in 0..len {
        let idx = offset + i;
        if idx >= out.len() {
            break;
        }
        let t = i as f32 / SR as f32;
        let env = (-t * vp.decay).exp();
        if env < 0.0005 {
            break;
        }
        let atk = if t < vp.attack {
            let x = t / vp.attack;
            x * x * (3.0 - 2.0 * x)
        } else {
            1.0
        };
        let remain = (out.len().saturating_sub(idx)) as f32 / SR as f32;
        let tail_fade = if remain < 0.012 { remain / 0.012 } else { 1.0 };
        let v = match kind {
            Kind::Soft => {
                let x = 2.0 * std::f32::consts::PI * freq * t;
                x.sin() + 0.16 * (2.0 * x).sin()
            }
            Kind::Click => {
                let n = rng.next();
                lp += 0.16 * (n - lp);
                let noise_env = if t < 0.009 { 1.0 - t / 0.009 } else { 0.0 };
                let x = 2.0 * std::f32::consts::PI * freq * t;
                0.6 * lp * noise_env * 2.2 + (x.sin() + 0.1 * (2.0 * x).sin()) * 0.85
            }
            Kind::Deep => {
                let glide = 1.0 - 0.28 * (t / (dur * 0.001 + vp.tail)).min(1.0);
                phase += 2.0 * std::f32::consts::PI * freq * 0.5 * glide / SR as f32;
                phase.sin() + 0.12 * (2.0 * phase).sin()
            }
            Kind::Glass => {
                phase += 2.0 * std::f32::consts::PI * freq / SR as f32;
                mod_phase += 2.0 * std::f32::consts::PI * freq * 2.4 / SR as f32;
                let idx_mod = 1.6 * (-t * 7.5).exp();
                (phase + idx_mod * mod_phase.sin()).sin()
            }
        };
        out[idx] += v * env * atk * tail_fade * gain;
    }
}

fn synth(sfx: Sfx, pack: i64) -> Vec<u8> {
    let kind = pack_kind(pack);
    let notes = notes(sfx);
    let total_ms: f32 = notes.iter().map(|(_, ms, _)| *ms).sum::<f32>() + voice_params(kind).tail * 1000.0 + 60.0;
    let mut buf = vec![0.0f32; (SR as f32 * total_ms * 0.001) as usize];
    let mut offset = 0usize;
    for (freq, ms, gain) in notes {
        render_note(kind, *freq, *ms, *gain, &mut buf, offset);
        offset += (*ms * 0.001 * SR as f32) as usize;
    }
    let mut peak = 0.0f32;
    for v in &buf {
        peak = peak.max(v.abs());
    }
    let norm = if peak > 0.001 { 0.82 / peak } else { 1.0 };
    let pcm: Vec<i16> = buf
        .iter()
        .map(|v| {
            let x = v * norm;
            let shaped = x / (1.0 + 0.25 * x.abs());
            (shaped.clamp(-1.0, 1.0) * i16::MAX as f32) as i16
        })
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

static PACKS: Mutex<Option<([Vec<u8>; 7], bool)>> = Mutex::new(None);

pub fn configure(pack: i64, enabled: bool) {
    let built = (0..7).map(|i| synth(Sfx::from(i), pack)).collect::<Vec<_>>();
    let arr: [Vec<u8>; 7] = built.try_into().unwrap_or_else(|_| unreachable!());
    if let Ok(mut g) = PACKS.lock() {
        *g = Some((arr, enabled));
    }
}

pub fn set_enabled(enabled: bool) {
    if let Ok(mut g) = PACKS.lock() {
        if let Some((_, e)) = g.as_mut() {
            *e = enabled;
        }
    }
}

pub fn play(sfx: Sfx) {
    let Some(bytes) = (if let Ok(g) = PACKS.lock() {
        g.as_ref()
            .and_then(|(arr, enabled)| if *enabled { Some(arr[sfx as usize].as_ptr()) } else { None })
    } else {
        None
    }) else {
        return;
    };
    unsafe {
        PlaySoundW(
            bytes as windows_sys::core::PCWSTR,
            std::ptr::null_mut(),
            windows_sys::Win32::Media::Audio::SND_MEMORY
                | windows_sys::Win32::Media::Audio::SND_ASYNC
                | windows_sys::Win32::Media::Audio::SND_NODEFAULT,
        );
    }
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
