use crate::dsp;
use crate::sampler::{AdsrSource, SharedBufferSource};
use rodio::{OutputStreamHandle, Sink};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

fn reverse_audio_buffer(buffer: &[f32], channels: usize) -> Vec<f32> {
    if channels == 0 || buffer.is_empty() {
        return Vec::new();
    }
    let total_frames = buffer.len() / channels;
    let mut reversed = vec![0.0f32; buffer.len()];
    for i in 0..total_frames {
        let src_frame = total_frames - 1 - i;
        for c in 0..channels {
            reversed[i * channels + c] = buffer[src_frame * channels + c];
        }
    }
    reversed
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessResult {
    pub samples: Vec<Vec<f32>>,
    pub sample_rate: u32,
    pub channels: u32,
    pub detected_bpm: f32,
    pub grid_offset: f32,
}

#[tauri::command]
pub async fn process_audio_file(
    state: tauri::State<'_, Mutex<SamplerState>>,
    input_path: String,
    fft_size: usize,
    hop_percent: f32,
    mode: String,
    contrast: bool,
    threshold: f32,
    boost_exp: f32,
    suppress_exp: f32,
    frame_weighting: bool,
    tonal_threshold: f32,
    frame_weight_power: f32,
    fade: f32,
    seed: Option<u64>,
    max_seconds: Option<f32>,
    duration: f32,
) -> Result<ProcessResult, String> {
    // 1. Decode audio file
    let (mut samples, sample_rate, channels) = dsp::decode_audio(&input_path)?;
    let (detected_bpm, grid_offset) = dsp::estimate_bpm_and_offset(&input_path, &samples, sample_rate);

    // 3. Limit duration of input to analyze
    if let Some(sec) = max_seconds {
        let max_samples = (sec * sample_rate as f32).round() as usize;
        for c in 0..channels as usize {
            if samples[c].len() > max_samples {
                samples[c].truncate(max_samples);
            }
        }
    }

    // 4. Calculate analysis hop size
    let analysis_hop = ((fft_size as f32 * hop_percent / 100.0).round() as usize).max(1);

    // 5. Compute average spectrum
    let avg_mag = dsp::compute_average_spectrum(
        &samples,
        sample_rate,
        fft_size,
        analysis_hop,
        &mode,
        contrast,
        threshold,
        boost_exp,
        suppress_exp,
        frame_weighting,
        tonal_threshold,
        frame_weight_power,
    )?;

    // 6. Synthesize audio buffer
    let synthesis_hop = fft_size / 4;
    let out_samples = dsp::synthesize_from_average(
        &avg_mag,
        sample_rate,
        fft_size,
        synthesis_hop,
        duration,
        fade,
        seed,
    )?;

    // Save to SamplerState
    let out_channels = out_samples.len();
    if out_channels > 0 {
        let num_frames = out_samples[0].len();
        let mut interleaved = Vec::with_capacity(num_frames * out_channels);
        for i in 0..num_frames {
            for c in 0..out_channels {
                interleaved.push(out_samples[c][i]);
            }
        }

        let mut sampler = state.lock().map_err(|e| e.to_string())?;
        sampler.samples = Arc::new(interleaved.clone());
        let reversed = reverse_audio_buffer(&interleaved, out_channels);
        sampler.reversed_samples = Arc::new(reversed);
        sampler.sample_rate = sample_rate;
        sampler.channels = out_channels as u16;
        sampler.detected_bpm = detected_bpm;

        // Reset range on new synthesis
        sampler.start_percent = 0.0;
        sampler.end_percent = 1.0;

        sampler.active_voices.clear();
        sampler.releasing_voices.clear();
    }

    Ok(ProcessResult {
        samples: out_samples,
        sample_rate,
        channels,
        detected_bpm,
        grid_offset,
    })
}

#[tauri::command]
pub async fn export_wav_file(
    samples: Vec<Vec<f32>>,
    sample_rate: u32,
    output_path: String,
) -> Result<(), String> {
    if samples.is_empty() {
        return Err("No samples to export".to_string());
    }
    let channels = samples.len();
    let num_frames = samples[0].len();

    let spec = hound::WavSpec {
        channels: channels as u16,
        sample_rate,
        bits_per_sample: 24,
        sample_format: hound::SampleFormat::Int,
    };

    let mut writer = hound::WavWriter::create(output_path, spec)
        .map_err(|e| format!("Failed to create WAV writer: {}", e))?;

    for i in 0..num_frames {
        for c in 0..channels {
            let x = samples[c][i];
            let sample = (x * 8388607.0).clamp(-8388608.0, 8388607.0).round() as i32;
            writer
                .write_sample(sample)
                .map_err(|e| format!("Failed to write sample: {}", e))?;
        }
    }

    writer
        .finalize()
        .map_err(|e| format!("Failed to finalize WAV file: {}", e))?;
    Ok(())
}

pub struct ActiveVoice {
    pub note: u8,
    pub sink: Sink,
    pub released: Arc<AtomicBool>,
    pub playhead_tracker: Arc<AtomicU32>,
}

const MAX_GRANULAR_RELEASING_VOICES: usize = 4;

pub struct SamplerState {
    pub stream_handle: Option<OutputStreamHandle>,
    pub samples: Arc<Vec<f32>>,
    pub reversed_samples: Arc<Vec<f32>>,
    pub sample_rate: u32,
    pub channels: u16,

    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,

    pub volume: f32,
    pub root_note: u8,
    pub loop_enabled: bool,
    pub lpf_cutoff: Arc<std::sync::atomic::AtomicU32>,
    pub hpf_cutoff: Arc<std::sync::atomic::AtomicU32>,
    pub filter_env: Arc<std::sync::atomic::AtomicU32>,

    pub active_voices: HashMap<u8, ActiveVoice>,
    pub releasing_voices: Vec<ActiveVoice>,

    // Range constraints
    pub start_percent: f32,
    pub end_percent: f32,

    pub granular_mode: bool,
    pub granular_buffer_size: usize,
    pub loop_fade_ms: f32,
    pub granular_speed: Arc<std::sync::atomic::AtomicU32>,
    pub detected_bpm: f32,
    pub reverse: Arc<std::sync::atomic::AtomicBool>,
    pub mono: Arc<std::sync::atomic::AtomicBool>,
}

impl SamplerState {
    pub fn new(stream_handle: Option<OutputStreamHandle>) -> Self {
        Self {
            stream_handle,
            samples: Arc::new(Vec::new()),
            reversed_samples: Arc::new(Vec::new()),
            sample_rate: 44100,
            channels: 2,
            attack: 0.20,
            decay: 1.00,
            sustain: 0.80,
            release: 2.00,
            volume: 0.8,
            root_note: 60,
            loop_enabled: true,
            lpf_cutoff: Arc::new(std::sync::atomic::AtomicU32::new(20000.0f32.to_bits())),
            hpf_cutoff: Arc::new(std::sync::atomic::AtomicU32::new(20.0f32.to_bits())),
            filter_env: Arc::new(std::sync::atomic::AtomicU32::new(0.0f32.to_bits())),
            active_voices: HashMap::new(),
            releasing_voices: Vec::new(),
            start_percent: 0.0,
            end_percent: 1.0,
            granular_mode: false,
            granular_buffer_size: 2048,
            loop_fade_ms: 50.0,
            granular_speed: Arc::new(std::sync::atomic::AtomicU32::new(1.0f32.to_bits())),
            detected_bpm: 120.0,
            reverse: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            mono: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }
}

#[tauri::command]
pub fn play_note(state: tauri::State<'_, Mutex<SamplerState>>, note: u8) -> Result<(), String> {
    let mut sampler = state.lock().map_err(|e| e.to_string())?;

    if sampler.samples.is_empty() {
        return Ok(());
    }

    println!(
        "Rust [play_note] note={} volume={} A={} D={} S={} R={}",
        note, sampler.volume, sampler.attack, sampler.decay, sampler.sustain, sampler.release
    );

    // Clean up finished voices
    sampler.active_voices.retain(|_, voice| !voice.sink.empty());
    sampler.releasing_voices.retain(|voice| !voice.sink.empty());

    // If note is already playing, release it and move it to releasing_voices
    if let Some(voice) = sampler.active_voices.remove(&note) {
        voice.released.store(true, Ordering::SeqCst);
        sampler.releasing_voices.push(voice);
    }

    if sampler.granular_mode && sampler.releasing_voices.len() > MAX_GRANULAR_RELEASING_VOICES {
        let excess = sampler.releasing_voices.len() - MAX_GRANULAR_RELEASING_VOICES;
        sampler.releasing_voices.drain(0..excess);
    }

    let handle = sampler
        .stream_handle
        .as_ref()
        .ok_or_else(|| "Audio output device is not initialized".to_string())?;

    let sink =
        Sink::try_new(handle).map_err(|e| format!("Failed to create audio voice sink: {}", e))?;

    sink.set_volume(sampler.volume);

    let playback_rate = 2.0f32.powf((note as f32 - sampler.root_note as f32) / 12.0);

    let total_frames = if sampler.channels > 0 {
        sampler.samples.len() / sampler.channels as usize
    } else {
        0
    };

    let start_frame = (sampler.start_percent * total_frames as f32) as usize;
    let end_frame = (sampler.end_percent * total_frames as f32) as usize;

    let tracker = Arc::new(AtomicU32::new(start_frame as u32));

    let loop_fade_samples = (sampler.loop_fade_ms * sampler.sample_rate as f32 / 1000.0) as usize;

    let speed_val = f32::from_bits(sampler.granular_speed.load(Ordering::Relaxed));
    println!("Rust [play_note] granular_speed={}", speed_val);

    let released = Arc::new(AtomicBool::new(false));
    let buffer_source = SharedBufferSource::new(
        sampler.samples.clone(),
        sampler.reversed_samples.clone(),
        sampler.channels,
        sampler.sample_rate,
        playback_rate,
        sampler.loop_enabled,
        start_frame,
        end_frame,
        tracker.clone(),
        sampler.granular_mode,
        loop_fade_samples,
        sampler.release,
        sampler.granular_buffer_size,
        sampler.granular_speed.clone(),
        sampler.reverse.clone(),
    );

    let adsr_source = AdsrSource::new(
        buffer_source,
        released.clone(),
        sampler.attack,
        sampler.decay,
        sampler.sustain,
        sampler.release,
        sampler.lpf_cutoff.clone(),
        sampler.hpf_cutoff.clone(),
        sampler.filter_env.clone(),
        sampler.mono.clone(),
    );

    sink.append(adsr_source);

    sampler
        .active_voices
        .insert(
            note,
            ActiveVoice {
                note,
                sink,
                released,
                playhead_tracker: tracker,
            },
        );

    Ok(())
}

#[tauri::command]
pub fn stop_note(state: tauri::State<'_, Mutex<SamplerState>>, note: u8) -> Result<(), String> {
    let mut sampler = state.lock().map_err(|e| e.to_string())?;

    // If the voice is active, move it to releasing_voices and trigger release
    if let Some(voice) = sampler.active_voices.remove(&note) {
        voice.released.store(true, Ordering::SeqCst);
        sampler.releasing_voices.push(voice);
    }

    Ok(())
}

#[tauri::command]
pub fn release_all_notes(state: tauri::State<'_, Mutex<SamplerState>>) -> Result<(), String> {
    let mut sampler = state.lock().map_err(|e| e.to_string())?;

    // Move all active voices to releasing_voices and mark them released
    let mut voices: Vec<ActiveVoice> = sampler.active_voices.drain().map(|(_, v)| v).collect();
    for voice in &voices {
        voice.released.store(true, Ordering::SeqCst);
    }
    sampler.releasing_voices.append(&mut voices);

    Ok(())
}

#[tauri::command]
pub fn panic_sampler(state: tauri::State<'_, Mutex<SamplerState>>) -> Result<(), String> {
    let mut sampler = state.lock().map_err(|e| e.to_string())?;
    sampler.active_voices.clear();
    sampler.releasing_voices.clear();
    Ok(())
}

#[tauri::command]
pub fn update_sampler_adsr(
    state: tauri::State<'_, Mutex<SamplerState>>,
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
) -> Result<(), String> {
    let mut sampler = state.lock().map_err(|e| e.to_string())?;
    println!(
        "Rust [update_sampler_adsr] attack={} decay={} sustain={} release={}",
        attack, decay, sustain, release
    );
    sampler.attack = attack;
    sampler.decay = decay;
    sampler.sustain = sustain;
    sampler.release = release;
    Ok(())
}

#[tauri::command]
pub fn update_sampler_volume(
    state: tauri::State<'_, Mutex<SamplerState>>,
    volume: f32,
) -> Result<(), String> {
    let mut sampler = state.lock().map_err(|e| e.to_string())?;
    sampler.volume = volume;
    for voice in sampler.active_voices.values() {
        voice.sink.set_volume(volume);
    }
    for voice in &sampler.releasing_voices {
        voice.sink.set_volume(volume);
    }
    Ok(())
}

#[tauri::command]
pub fn update_sampler_root_note(
    state: tauri::State<'_, Mutex<SamplerState>>,
    root_note: u8,
) -> Result<(), String> {
    let mut sampler = state.lock().map_err(|e| e.to_string())?;
    sampler.root_note = root_note;
    Ok(())
}

#[tauri::command]
pub fn update_sampler_loop(
    state: tauri::State<'_, Mutex<SamplerState>>,
    loop_enabled: bool,
) -> Result<(), String> {
    let mut sampler = state.lock().map_err(|e| e.to_string())?;
    sampler.loop_enabled = loop_enabled;
    Ok(())
}

#[tauri::command]
pub fn update_sampler_granular_mode(
    state: tauri::State<'_, Mutex<SamplerState>>,
    enabled: bool,
) -> Result<(), String> {
    let mut sampler = state.lock().map_err(|e| e.to_string())?;
    sampler.granular_mode = enabled;
    Ok(())
}

#[tauri::command]
pub fn update_sampler_granular_buffer_size(
    state: tauri::State<'_, Mutex<SamplerState>>,
    size: usize,
) -> Result<(), String> {
    let mut sampler = state.lock().map_err(|e| e.to_string())?;
    sampler.granular_buffer_size = size;
    Ok(())
}

#[tauri::command]
pub fn update_sampler_granular_speed(
    state: tauri::State<'_, Mutex<SamplerState>>,
    speed: f32,
) -> Result<(), String> {
    let sampler = state.lock().map_err(|e| e.to_string())?;
    println!("Rust [update_sampler_granular_speed] speed={}", speed);
    sampler
        .granular_speed
        .store(speed.clamp(0.01, 10.0).to_bits(), Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub fn update_sampler_loop_fade(
    state: tauri::State<'_, Mutex<SamplerState>>,
    fade_ms: f32,
) -> Result<(), String> {
    let mut sampler = state.lock().map_err(|e| e.to_string())?;
    sampler.loop_fade_ms = fade_ms;
    Ok(())
}

#[tauri::command]
pub fn update_sampler_lpf_cutoff(
    state: tauri::State<'_, Mutex<SamplerState>>,
    lpf_cutoff: f32,
) -> Result<(), String> {
    let sampler = state.lock().map_err(|e| e.to_string())?;
    sampler
        .lpf_cutoff
        .store(lpf_cutoff.to_bits(), Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub fn update_sampler_hpf_cutoff(
    state: tauri::State<'_, Mutex<SamplerState>>,
    hpf_cutoff: f32,
) -> Result<(), String> {
    let sampler = state.lock().map_err(|e| e.to_string())?;
    sampler
        .hpf_cutoff
        .store(hpf_cutoff.to_bits(), Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub fn update_sampler_filter_env(
    state: tauri::State<'_, Mutex<SamplerState>>,
    filter_env: f32,
) -> Result<(), String> {
    let sampler = state.lock().map_err(|e| e.to_string())?;
    sampler
        .filter_env
        .store(filter_env.to_bits(), Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub fn get_active_voice_count(state: tauri::State<'_, Mutex<SamplerState>>) -> Result<u32, String> {
    let mut sampler = state.lock().map_err(|e| e.to_string())?;
    sampler.active_voices.retain(|_, voice| !voice.sink.empty());
    sampler.releasing_voices.retain(|voice| !voice.sink.empty());
    Ok((sampler.active_voices.len() + sampler.releasing_voices.len()) as u32)
}

#[tauri::command]
pub fn update_sampler_range(
    state: tauri::State<'_, Mutex<SamplerState>>,
    start_percent: f32,
    end_percent: f32,
) -> Result<(), String> {
    let mut sampler = state.lock().map_err(|e| e.to_string())?;
    sampler.start_percent = start_percent.clamp(0.0, 1.0);
    sampler.end_percent = end_percent
        .clamp(0.0, 1.0)
        .max(sampler.start_percent + 0.00001);
    Ok(())
}

#[tauri::command]
pub fn get_sampler_playheads(
    state: tauri::State<'_, Mutex<SamplerState>>,
) -> Result<Vec<(u8, f32)>, String> {
    let mut sampler = state.lock().map_err(|e| e.to_string())?;
    sampler.active_voices.retain(|_, voice| !voice.sink.empty());
    sampler.releasing_voices.retain(|voice| !voice.sink.empty());

    let mut playheads = Vec::new();
    let total_frames = if sampler.channels > 0 {
        sampler.samples.len() / sampler.channels as usize
    } else {
        0
    };

    if total_frames > 0 {
        for voice in sampler.active_voices.values() {
            let current_frame = voice.playhead_tracker.load(Ordering::Relaxed);
            if current_frame != u32::MAX {
                let ratio = current_frame as f32 / total_frames as f32;
                playheads.push((voice.note, ratio));
            }
        }
        for voice in &sampler.releasing_voices {
            let current_frame = voice.playhead_tracker.load(Ordering::Relaxed);
            if current_frame != u32::MAX {
                let ratio = current_frame as f32 / total_frames as f32;
                playheads.push((voice.note, ratio));
            }
        }
    }

    Ok(playheads)
}

#[tauri::command]
pub async fn load_raw_audio_file(
    state: tauri::State<'_, Mutex<SamplerState>>,
    input_path: String,
    max_seconds: Option<f32>,
) -> Result<ProcessResult, String> {
    // 1. Decode audio file
    let (mut samples, sample_rate, channels) = dsp::decode_audio(&input_path)?;
    let (detected_bpm, grid_offset) = dsp::estimate_bpm_and_offset(&input_path, &samples, sample_rate);

    // 2. Limit duration of input if requested
    if let Some(sec) = max_seconds {
        let max_samples = (sec * sample_rate as f32).round() as usize;
        for c in 0..channels as usize {
            if samples[c].len() > max_samples {
                samples[c].truncate(max_samples);
            }
        }
    }

    // Save to SamplerState
    let out_channels = samples.len();
    if out_channels > 0 {
        let num_frames = samples[0].len();
        let mut interleaved = Vec::with_capacity(num_frames * out_channels);
        for i in 0..num_frames {
            for c in 0..out_channels {
                interleaved.push(samples[c][i]);
            }
        }

        let mut sampler = state.lock().map_err(|e| e.to_string())?;
        sampler.samples = Arc::new(interleaved.clone());
        let reversed = reverse_audio_buffer(&interleaved, out_channels as usize);
        sampler.reversed_samples = Arc::new(reversed);
        sampler.sample_rate = sample_rate;
        sampler.channels = out_channels as u16;
        sampler.detected_bpm = detected_bpm;

        // Reset range on new load
        sampler.start_percent = 0.0;
        sampler.end_percent = 1.0;

        sampler.active_voices.clear();
        sampler.releasing_voices.clear();
    }

    Ok(ProcessResult {
        samples,
        sample_rate,
        channels,
        detected_bpm,
        grid_offset,
    })
}

#[tauri::command]
pub fn update_sampler_reverse(
    state: tauri::State<'_, Mutex<SamplerState>>,
    reverse: bool,
) -> Result<(), String> {
    let sampler = state.lock().map_err(|e| e.to_string())?;
    sampler.reverse.store(reverse, Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub fn update_sampler_mono(
    state: tauri::State<'_, Mutex<SamplerState>>,
    mono: bool,
) -> Result<(), String> {
    let sampler = state.lock().map_err(|e| e.to_string())?;
    sampler.mono.store(mono, Ordering::Relaxed);
    Ok(())
}
