mod dsp;
mod sampler;
mod editor;

use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU16, Ordering};
use serde::{Deserialize, Serialize};
use sampler::{VstVoice, VstAdsr};

#[derive(Clone, Copy, Debug)]
pub enum GuiNoteEvent {
    NoteOn { note: u8, velocity: f32 },
    NoteOff { note: u8 },
}

pub fn trace_log(_msg: &str) {
    // Logging is disabled to prevent blocking file I/O lag in the VST GUI/audio thread.
}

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


#[derive(Debug, Clone, Copy, PartialEq, Eq, Enum)]
pub enum FftSize {
    #[name = "512"]
    Fft512,
    #[name = "1024"]
    Fft1024,
    #[name = "2048"]
    Fft2048,
    #[name = "4096"]
    Fft4096,
    #[name = "8192"]
    Fft8192,
    #[name = "16384"]
    Fft16384,
}

impl FftSize {
    pub fn to_size(&self) -> usize {
        match self {
            FftSize::Fft512 => 512,
            FftSize::Fft1024 => 1024,
            FftSize::Fft2048 => 2048,
            FftSize::Fft4096 => 4096,
            FftSize::Fft8192 => 8192,
            FftSize::Fft16384 => 16384,
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
struct SerializedSamplerState {
    file_path: Option<String>,
    pad_samples: Option<Vec<f32>>,
    pad_sample_rate: u32,
    pad_channels: u16,
    crop_start_percent: Option<f32>,
    crop_end_percent: Option<f32>,
    detected_bpm: Option<f32>,
    grid_offset: Option<f32>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(from = "SerializedSamplerState", into = "SerializedSamplerState")]
pub struct SamplerPersistedState {
    pub file_path: Option<String>,
    pub pad_samples: Option<Vec<f32>>,
    pub pad_sample_rate: u32,
    pub pad_channels: u16,
    
    #[serde(skip)]
    pub start_percent: f32,
    #[serde(skip)]
    pub end_percent: f32,
    
    pub crop_start_percent: Option<f32>,
    pub crop_end_percent: Option<f32>,
    
    pub detected_bpm: Option<f32>,
    pub grid_offset: Option<f32>,
}

impl Default for SamplerPersistedState {
    fn default() -> Self {
        Self {
            file_path: None,
            pad_samples: None,
            pad_sample_rate: 44100,
            pad_channels: 2,
            start_percent: 0.0,
            end_percent: 1.0,
            crop_start_percent: None,
            crop_end_percent: None,
            detected_bpm: None,
            grid_offset: None,
        }
    }
}

impl From<SamplerPersistedState> for SerializedSamplerState {
    fn from(state: SamplerPersistedState) -> Self {
        let start = state.start_percent.clamp(0.0, 1.0);
        let end = state.end_percent.clamp(0.0, 1.0);

        let (cropped_samples, crop_start, crop_end) = if let Some(samples) = state.pad_samples {
            if end > start && samples.len() > 0 && state.pad_channels > 0 {
                let ch = state.pad_channels as usize;
                let total_frames = samples.len() / ch;

                let orig_start_crop = state.crop_start_percent.unwrap_or(0.0);
                let orig_end_crop = state.crop_end_percent.unwrap_or(1.0);

                let crop_len = orig_end_crop - orig_start_crop;
                let s_fraction = if crop_len > 0.0 { ((start - orig_start_crop) / crop_len).clamp(0.0, 1.0) } else { 0.0 };
                let e_fraction = if crop_len > 0.0 { ((end - orig_start_crop) / crop_len).clamp(0.0, 1.0) } else { 1.0 };

                let start_frame = (s_fraction * total_frames as f32) as usize;
                let end_frame = (e_fraction * total_frames as f32) as usize;
                let start_frame = start_frame.min(total_frames);
                let end_frame = end_frame.min(total_frames).max(start_frame + 1);

                let start_idx = start_frame * ch;
                let end_idx = end_frame * ch;
                let cropped = samples[start_idx..end_idx].to_vec();

                (Some(cropped), Some(start), Some(end))
            } else {
                (Some(samples), state.crop_start_percent, state.crop_end_percent)
            }
        } else {
            (None, None, None)
        };

        Self {
            file_path: state.file_path,
            pad_samples: cropped_samples,
            pad_sample_rate: state.pad_sample_rate,
            pad_channels: state.pad_channels,
            crop_start_percent: crop_start,
            crop_end_percent: crop_end,
            detected_bpm: state.detected_bpm,
            grid_offset: state.grid_offset,
        }
    }
}

impl From<SerializedSamplerState> for SamplerPersistedState {
    fn from(s: SerializedSamplerState) -> Self {
        Self {
            file_path: s.file_path,
            pad_samples: s.pad_samples,
            pad_sample_rate: s.pad_sample_rate,
            pad_channels: s.pad_channels,
            start_percent: 0.0,
            end_percent: 1.0,
            crop_start_percent: s.crop_start_percent,
            crop_end_percent: s.crop_end_percent,
            detected_bpm: s.detected_bpm,
            grid_offset: s.grid_offset,
        }
    }
}

#[derive(Params)]
pub struct PadSamplerParams {
    #[id = "volume"]
    pub volume: FloatParam,

    #[id = "attack"]
    pub attack: FloatParam,

    #[id = "decay"]
    pub decay: FloatParam,

    #[id = "sustain"]
    pub sustain: FloatParam,

    #[id = "release"]
    pub release: FloatParam,

    #[id = "lpf_cutoff"]
    pub lpf_cutoff: FloatParam,

    #[id = "hpf_cutoff"]
    pub hpf_cutoff: FloatParam,

    #[id = "filter_env"]
    pub filter_env: FloatParam,

    #[id = "root_note"]
    pub root_note: IntParam,

    #[id = "loop_enabled"]
    pub loop_enabled: BoolParam,

    #[id = "loop_fade_ms"]
    pub loop_fade_ms: FloatParam,

    #[id = "start_percent"]
    pub start_percent: FloatParam,

    #[id = "end_percent"]
    pub end_percent: FloatParam,

    #[id = "granular_mode"]
    pub granular_mode: BoolParam,

    #[id = "reverse"]
    pub reverse: BoolParam,

    #[id = "granular_speed"]
    pub granular_speed: FloatParam,

    #[id = "bpm_sync"]
    pub bpm_sync: BoolParam,

    #[id = "grid_snap"]
    pub grid_snap: BoolParam,

    #[id = "grid_division"]
    pub grid_division: IntParam,

    // DSP params
    #[id = "fft_size"]
    pub fft_size: EnumParam<FftSize>,

    #[id = "hop_percent"]
    pub hop_percent: FloatParam,

    #[id = "mode_rms"]
    pub mode_rms: BoolParam,

    #[id = "contrast"]
    pub contrast: BoolParam,

    #[id = "threshold"]
    pub threshold: FloatParam,

    #[id = "boost_exp"]
    pub boost_exp: FloatParam,

    #[id = "suppress_exp"]
    pub suppress_exp: FloatParam,

    #[id = "duration"]
    pub duration: FloatParam,

    #[id = "fade"]
    pub fade: FloatParam,

    #[id = "seed"]
    pub seed: IntParam,

    #[id = "mono"]
    pub mono: BoolParam,

    // Persisted state (file path & audio samples) using standard Mutex
    #[persist = "persisted_state"]
    pub persisted_state: Mutex<SamplerPersistedState>,

    // Persist editor state (window size, position, scale)
    #[persist = "editor_state"]
    pub editor_state: Arc<EguiState>,
}

impl Default for PadSamplerParams {
    fn default() -> Self {
        trace_log("PadSamplerParams::default() - start");
        let s = Self {
            volume: FloatParam::new(
                "Volume",
                0.8,
                FloatRange::Linear { min: 0.0, max: 2.0 },
            ),
            attack: FloatParam::new(
                "Attack",
                0.2,
                FloatRange::Skewed {
                    min: 0.01,
                    max: 8.0,
                    factor: 3.0,
                },
            ),
            decay: FloatParam::new(
                "Decay",
                1.0,
                FloatRange::Skewed {
                    min: 0.01,
                    max: 8.0,
                    factor: 3.0,
                },
            ),
            sustain: FloatParam::new(
                "Sustain",
                0.8,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            ),
            release: FloatParam::new(
                "Release",
                2.0,
                FloatRange::Skewed {
                    min: 0.05,
                    max: 10.0,
                    factor: 3.0,
                },
            ),
            lpf_cutoff: FloatParam::new(
                "LPF Cutoff",
                20000.0,
                FloatRange::Skewed {
                    min: 20.0,
                    max: 20000.0,
                    factor: 0.25,
                },
            ),
            hpf_cutoff: FloatParam::new(
                "HPF Cutoff",
                20.0,
                FloatRange::Skewed {
                    min: 20.0,
                    max: 20000.0,
                    factor: 0.25,
                },
            ),
            filter_env: FloatParam::new(
                "Filter Env",
                0.0,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            ),
            root_note: IntParam::new(
                "Root Note",
                60,
                IntRange::Linear { min: 0, max: 127 },
            ),
            loop_enabled: BoolParam::new("Loop", true),
            loop_fade_ms: FloatParam::new(
                "Loop Fade",
                50.0,
                FloatRange::Linear { min: 0.0, max: 500.0 },
            ),
            start_percent: FloatParam::new(
                "Start %",
                0.0,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            ),
            end_percent: FloatParam::new(
                "End %",
                1.0,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            ),
            granular_mode: BoolParam::new("Granular Mode", false),
            reverse: BoolParam::new("Reverse", false),
            granular_speed: FloatParam::new(
                "Granular Speed",
                1.0,
                FloatRange::Linear { min: 0.1, max: 3.0 },
            ),
            bpm_sync: BoolParam::new("BPM Sync", false),
            grid_snap: BoolParam::new("Grid Snap", false),
            grid_division: IntParam::new(
                "Grid Division",
                1,
                IntRange::Linear { min: 1, max: 4 },
            ),
            
            // DSP Params
            fft_size: EnumParam::new("FFT Size", FftSize::Fft8192),
            hop_percent: FloatParam::new(
                "Hop %",
                25.0,
                FloatRange::Linear { min: 5.0, max: 100.0 },
            ),
            mode_rms: BoolParam::new("RMS Mode", false),
            contrast: BoolParam::new("Contrast", true),
            threshold: FloatParam::new(
                "Threshold %",
                30.0,
                FloatRange::Linear { min: 1.0, max: 99.0 },
            ),
            boost_exp: FloatParam::new(
                "Boost Exp",
                1.0,
                FloatRange::Linear { min: 0.2, max: 2.0 },
            ),
            suppress_exp: FloatParam::new(
                "Suppress Exp",
                1.5,
                FloatRange::Linear { min: 1.0, max: 5.0 },
            ),
            duration: FloatParam::new(
                "Duration",
                10.0,
                FloatRange::Linear { min: 3.0, max: 45.0 },
            ),
            fade: FloatParam::new(
                "Fade",
                0.0,
                FloatRange::Linear { min: 0.0, max: 15.0 },
            ),
            seed: IntParam::new(
                "Seed",
                7,
                IntRange::Linear { min: 1, max: 99 },
            ),
            mono: BoolParam::new("Mono", false),
            
            persisted_state: Mutex::new(SamplerPersistedState::default()),
            editor_state: EguiState::from_size(975, 724),
        };
        trace_log("PadSamplerParams::default() - end");
        s
    }
}

pub struct PadSamplerVst {
    params: Arc<PadSamplerParams>,
    
    // Shared state between background thread and real-time audio thread
    pad_buffer: Arc<Mutex<Option<Arc<Vec<f32>>>>>,
    pad_sample_rate: Arc<AtomicU32>,
    pad_channels: Arc<AtomicU16>,
    
    // Status tracking for GUI
    is_generating: Arc<AtomicBool>,
    status_message: Arc<Mutex<String>>,
    
    // Audio thread local state (never locked, only updated when try_lock succeeds)
    local_pad_buffer: Option<Arc<Vec<f32>>>,
    local_reversed_buffer: Option<Arc<Vec<f32>>>,
    active_voices: Vec<VstVoice>,

    // Pitch bend state (local to audio thread)
    pitch_bend: f32,

    // Active voice count shared with the editor GUI thread
    active_voice_count: Arc<AtomicU32>,

    // Active playhead positions (note, ratio) shared with the editor GUI thread
    pub playhead_ratios: Arc<Mutex<Vec<(u8, f32)>>>,

    // Queue for editor-triggered notes
    pub gui_note_queue: Arc<Mutex<Vec<GuiNoteEvent>>>,

    // Atomic crop offsets shared with the audio thread
    pub crop_start_percent: Arc<AtomicU32>,
    pub crop_end_percent: Arc<AtomicU32>,

    // Atomic BPM values (sample detected BPM and host transport BPM)
    pub detected_bpm: Arc<AtomicU32>,
    pub host_bpm: Arc<AtomicU32>,

    // Atomic grid offset (seconds, as bits)
    pub grid_offset: Arc<AtomicU32>,
}

impl Default for PadSamplerVst {
    fn default() -> Self {
        trace_log("PadSamplerVst::default() - start");
        let s = Self {
            params: Arc::new(PadSamplerParams::default()),
            pad_buffer: Arc::new(Mutex::new(None::<Arc<Vec<f32>>>)),
            pad_sample_rate: Arc::new(AtomicU32::new(44100)),
            pad_channels: Arc::new(AtomicU16::new(2)),
            is_generating: Arc::new(AtomicBool::new(false)),
            status_message: Arc::new(Mutex::new("No file loaded".to_string())),
            local_pad_buffer: None,
            local_reversed_buffer: None,
            active_voices: Vec::new(),
            pitch_bend: 0.5,
            active_voice_count: Arc::new(AtomicU32::new(0)),
            playhead_ratios: Arc::new(Mutex::new(Vec::new())),
            gui_note_queue: Arc::new(Mutex::new(Vec::new())),
            crop_start_percent: Arc::new(AtomicU32::new(0.0f32.to_bits())),
            crop_end_percent: Arc::new(AtomicU32::new(1.0f32.to_bits())),
            detected_bpm: Arc::new(AtomicU32::new(120.0f32.to_bits())),
            host_bpm: Arc::new(AtomicU32::new(120.0f32.to_bits())),
            grid_offset: Arc::new(AtomicU32::new(0.0f32.to_bits())),
        };
        trace_log("PadSamplerVst::default() - end");
        s
    }
}

impl PadSamplerVst {
    /// Static helper to trigger pad generation, allowing cloning for the editor closure.
    pub fn trigger_generation_static(
        path: String,
        params: Arc<PadSamplerParams>,
        pad_buffer: Arc<Mutex<Option<Arc<Vec<f32>>>>>,
        pad_sr: Arc<AtomicU32>,
        pad_ch: Arc<AtomicU16>,
        is_generating: Arc<AtomicBool>,
        status_message: Arc<Mutex<String>>,
        detected_bpm: Arc<AtomicU32>,
        grid_offset: Arc<AtomicU32>,
        raw_mode: bool,
    ) {
        // Grab current parameters values
        let fft_size = params.fft_size.value().to_size();
        let hop_percent = params.hop_percent.value();
        let mode = if params.mode_rms.value() { "rms".to_string() } else { "mean".to_string() };
        let contrast = params.contrast.value();
        let threshold = params.threshold.value() / 100.0;
        let boost_exp = params.boost_exp.value();
        let suppress_exp = params.suppress_exp.value();
        let duration = params.duration.value();
        let fade = params.fade.value();
        let seed = params.seed.value() as u64;

        is_generating.store(true, Ordering::SeqCst);
        
        std::thread::spawn(move || {
            {
                let mut status = status_message.lock().unwrap();
                *status = "Decoding audio...".to_string();
            }
            
            let result = (|| -> Result<(), String> {
                // 1. Decode
                let (samples, sample_rate, _channels) = dsp::decode_audio(&path)?;
                let (sample_bpm, sample_offset) = dsp::estimate_bpm_and_offset(&path, &samples, sample_rate);
                
                let out_samples = if raw_mode {
                    samples
                } else {
                    // 3. Hop size
                    let analysis_hop = ((fft_size as f32 * hop_percent / 100.0).round() as usize).max(1);
                    
                    // 4. Compute average spectrum
                    {
                        let mut status = status_message.lock().unwrap();
                        *status = "Analyzing spectrum...".to_string();
                    }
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
                        true, // frame weighting
                        0.5,  // tonal threshold
                        3.0,  // frame weighting power
                    )?;
                    
                    // 5. Synthesize
                    {
                        let mut status = status_message.lock().unwrap();
                        *status = "Synthesizing pad...".to_string();
                    }
                    let synthesis_hop = fft_size / 4;
                    dsp::synthesize_from_average(
                        &avg_mag,
                        sample_rate,
                        fft_size,
                        synthesis_hop,
                        duration,
                        fade,
                        Some(seed),
                    )?
                };
                
                // 6. Interleave and save
                let out_channels = out_samples.len();
                if out_channels > 0 {
                    let num_frames = out_samples[0].len();
                    let mut interleaved = Vec::with_capacity(num_frames * out_channels);
                    for i in 0..num_frames {
                        for c in 0..out_channels {
                            interleaved.push(out_samples[c][i]);
                        }
                    }
                    
                    pad_sr.store(sample_rate, Ordering::Relaxed);
                    pad_ch.store(out_channels as u16, Ordering::Relaxed);
                    detected_bpm.store(sample_bpm.to_bits(), Ordering::Relaxed);
                    grid_offset.store(sample_offset.to_bits(), Ordering::Relaxed);
                    
                    // Update state to be serialized by the host
                    {
                        let mut state = params.persisted_state.lock().unwrap();
                        state.file_path = Some(path.clone());
                        state.pad_samples = Some(interleaved.clone());
                        state.pad_sample_rate = sample_rate;
                        state.pad_channels = out_channels as u16;
                        state.crop_start_percent = Some(0.0);
                        state.crop_end_percent = Some(1.0);
                        state.detected_bpm = Some(sample_bpm);
                        state.grid_offset = Some(sample_offset);
                    }
                    
                    // Swap the buffer for the audio thread
                    let mut buf_guard = pad_buffer.lock().unwrap();
                    *buf_guard = Some(Arc::new(interleaved));
                }
                
                Ok(())
            })();
            
            {
                let mut status = status_message.lock().unwrap();
                match result {
                    Ok(_) => {
                        *status = "Ready".to_string();
                    }
                    Err(e) => {
                        *status = format!("Error: {}", e);
                    }
                }
            }
            is_generating.store(false, Ordering::SeqCst);
        });
    }
}

impl Plugin for PadSamplerVst {
    const NAME: &'static str = "Spectral Pad Sampler";
    const VENDOR: &'static str = "IPD Workshop";
    const URL: &'static str = "https://github.com/mantukin";
    const EMAIL: &'static str = "fee4man@gmail.com";
    const VERSION: &'static str = "3.0.0";

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            main_input_channels: None,
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
    ];

    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    const MIDI_OUTPUT: MidiConfig = MidiConfig::None;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        trace_log("PadSamplerVst::params() called");
        self.params.clone()
    }

    fn initialize(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        _buffer_config: &BufferConfig,
        _context: &mut impl InitContext<Self>,
    ) -> bool {
        trace_log("PadSamplerVst::initialize() - start");
        static INIT_PANIC_HOOK: std::sync::Once = std::sync::Once::new();
        INIT_PANIC_HOOK.call_once(|| {
            trace_log("PadSamplerVst::initialize() - setting panic hook");
            std::panic::set_hook(Box::new(|info| {
                let msg = match info.payload().downcast_ref::<&'static str>() {
                    Some(s) => *s,
                    None => match info.payload().downcast_ref::<String>() {
                        Some(s) => &s[..],
                        None => "Box<Any>",
                    },
                };
                let location = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_else(|| "unknown".to_string());
                let backtrace = std::backtrace::Backtrace::force_capture();
                let log_content = format!("Panic occurred: {}\nLocation: {}\nBacktrace:\n{}", msg, location, backtrace);
                let _ = std::fs::write("E:/GoogleDrive/My_scripts/My_apps/reverberated_average_pads/pad-sampler-vst/panic.log", log_content);
            }));
        });

        // Load serialized pad buffer if it exists in state
        trace_log("PadSamplerVst::initialize() - locking persisted_state");
        let state_guard = self.params.persisted_state.lock().unwrap();
        trace_log("PadSamplerVst::initialize() - persisted_state locked");
        if let Some(samples) = &state_guard.pad_samples {
            trace_log("PadSamplerVst::initialize() - restoring samples from state");
            let sample_rate = state_guard.pad_sample_rate;
            let channels = state_guard.pad_channels;
            
            self.pad_sample_rate.store(sample_rate, Ordering::Relaxed);
            self.pad_channels.store(channels, Ordering::Relaxed);
            
            let crop_start = state_guard.crop_start_percent.unwrap_or(0.0);
            let crop_end = state_guard.crop_end_percent.unwrap_or(1.0);
            self.crop_start_percent.store(crop_start.to_bits(), Ordering::Relaxed);
            self.crop_end_percent.store(crop_end.to_bits(), Ordering::Relaxed);
            
            let (bpm, offset) = match state_guard.detected_bpm {
                Some(bpm) => {
                    let offset = state_guard.grid_offset.unwrap_or(0.0);
                    (bpm, offset)
                }
                None => {
                    let path = state_guard.file_path.as_deref().unwrap_or("restored");
                    let mut deinterleaved = vec![Vec::with_capacity(samples.len() / channels as usize); channels as usize];
                    for (i, &sample) in samples.iter().enumerate() {
                        deinterleaved[i % channels as usize].push(sample);
                    }
                    dsp::estimate_bpm_and_offset(path, &deinterleaved, sample_rate)
                }
            };
            self.detected_bpm.store(bpm.to_bits(), Ordering::Relaxed);
            self.grid_offset.store(offset.to_bits(), Ordering::Relaxed);
            
            let mut buf_guard = self.pad_buffer.lock().unwrap();
            let arc_samples: Arc<Vec<f32>> = Arc::new(samples.clone());
            *buf_guard = Some(arc_samples);
            
            let mut status = self.status_message.lock().unwrap();
            *status = "Ready (Restored)".to_string();
            trace_log("PadSamplerVst::initialize() - samples restored successfully");
        }
        
        // Reset active voices and state
        self.active_voices.clear();
        self.local_pad_buffer = None;
        self.local_reversed_buffer = None;
        self.pitch_bend = 0.5;
        self.active_voice_count.store(0, Ordering::Relaxed);
        trace_log("PadSamplerVst::initialize() - end");
        true
    }

    fn reset(&mut self) {
        self.active_voices.clear();
        self.active_voice_count.store(0, Ordering::Relaxed);
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        static PROCESS_LOG_COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let count = PROCESS_LOG_COUNT.fetch_add(1, Ordering::Relaxed);
        if count < 5 {
            trace_log(&format!("PadSamplerVst::process() - call {}", count));
        }
        // Load channel count before buffer swap block
        let pad_ch = self.pad_channels.load(Ordering::Relaxed) as usize;

        // 1. Try to swap buffer if a new one was generated or restored
        if let Ok(guard) = self.pad_buffer.try_lock() {
            if let Some(buf) = &*guard {
                let is_new = match &self.local_pad_buffer {
                    Some(local) => !Arc::ptr_eq(local, buf),
                    None => true,
                };
                if is_new {
                    self.local_pad_buffer = Some(buf.clone());
                    let reversed = reverse_audio_buffer(buf, pad_ch);
                    self.local_reversed_buffer = Some(Arc::new(reversed));
                    self.active_voices.clear();
                    
                    if let Ok(state) = self.params.persisted_state.try_lock() {
                        let crop_start = state.crop_start_percent.unwrap_or(0.0);
                        let crop_end = state.crop_end_percent.unwrap_or(1.0);
                        let bpm = state.detected_bpm.unwrap_or(120.0);
                        let offset = state.grid_offset.unwrap_or(0.0);
                        self.crop_start_percent.store(crop_start.to_bits(), Ordering::Relaxed);
                        self.crop_end_percent.store(crop_end.to_bits(), Ordering::Relaxed);
                        self.detected_bpm.store(bpm.to_bits(), Ordering::Relaxed);
                        self.grid_offset.store(offset.to_bits(), Ordering::Relaxed);
                    }
                }
            } else {
                self.local_pad_buffer = None;
                self.local_reversed_buffer = None;
                self.active_voices.clear();
            }
        }

        let sample_rate = context.transport().sample_rate;
        let pad_sr = self.pad_sample_rate.load(Ordering::Relaxed) as f32;

        // Get current automatable sampler parameters
        let volume = self.params.volume.value();
        let attack = self.params.attack.value();
        let decay = self.params.decay.value();
        let sustain = self.params.sustain.value();
        let release = self.params.release.value();
        let lpf_cutoff = self.params.lpf_cutoff.value();
        let hpf_cutoff = self.params.hpf_cutoff.value();
        let filter_env = self.params.filter_env.value();
        let root_note = self.params.root_note.value() as u8;
        let loop_enabled = self.params.loop_enabled.value();
        
        let loop_fade_ms = self.params.loop_fade_ms.value();
        let start_percent = self.params.start_percent.value();
        let end_percent = self.params.end_percent.value();
        let granular_mode = self.params.granular_mode.value();
        let granular_speed = self.params.granular_speed.value() as f64;
        let reverse = self.params.reverse.value();
        let mono = self.params.mono.value();

        // Sync parameters back to persisted state for serialization
        if let Ok(mut state) = self.params.persisted_state.try_lock() {
            state.start_percent = start_percent;
            state.end_percent = end_percent;
        }

        let crop_start = f32::from_bits(self.crop_start_percent.load(Ordering::Relaxed));
        let crop_end = f32::from_bits(self.crop_end_percent.load(Ordering::Relaxed));

        // Read and sync BPMs
        let bpm_sync = self.params.bpm_sync.value();
        let detected_bpm_val = f32::from_bits(self.detected_bpm.load(Ordering::Relaxed));
        
        let host_bpm_val = if let Some(tempo) = context.transport().tempo {
            let bpm = tempo as f32;
            self.host_bpm.store(bpm.to_bits(), Ordering::Relaxed);
            bpm
        } else {
            let bpm = f32::from_bits(self.host_bpm.load(Ordering::Relaxed));
            if bpm <= 0.0 {
                self.host_bpm.store(120.0f32.to_bits(), Ordering::Relaxed);
                120.0
            } else {
                bpm
            }
        };

        let speed_multiplier = if bpm_sync && detected_bpm_val > 0.0 {
            (host_bpm_val / detected_bpm_val) as f64
        } else {
            1.0
        };

        // 2. Process GUI-triggered note events (non-blocking lock)
        if let Ok(mut queue) = self.gui_note_queue.try_lock() {
            for event in queue.drain(..) {
                match event {
                    GuiNoteEvent::NoteOn { note, velocity } => {
                        if let Some(buf) = &self.local_pad_buffer {
                            let pitch_factor = 2.0f32.powf((note as f32 - root_note as f32) / 12.0);
                            let step = (pitch_factor * (pad_sr / sample_rate)) as f64;
                            
                            // Prevent click on voice stealing/retriggering
                            for voice in &mut self.active_voices {
                                if voice.note == note && !voice.is_stolen {
                                    voice.is_stolen = true;
                                    voice.envelope.release_fast(sample_rate);
                                }
                            }

                            // Voice stealing if we exceed 16 voices
                            if self.active_voices.len() >= 16 {
                                let mut best_candidate_idx = None;
                                let mut lowest_gain = f32::MAX;
                                
                                for (idx, voice) in self.active_voices.iter().enumerate() {
                                    let gain = voice.envelope.current_gain;
                                    if voice.envelope.state == sampler::AdsrState::Release {
                                        let adjusted_gain = gain - 100.0;
                                        if adjusted_gain < lowest_gain {
                                            lowest_gain = adjusted_gain;
                                            best_candidate_idx = Some(idx);
                                        }
                                    } else if gain < lowest_gain {
                                        lowest_gain = gain;
                                        best_candidate_idx = Some(idx);
                                    }
                                }
                                
                                if let Some(idx) = best_candidate_idx {
                                    self.active_voices.remove(idx);
                                }
                            }

                            let active_buf = if reverse {
                                self.local_reversed_buffer.as_deref().unwrap_or(buf)
                            } else {
                                buf
                            };

                            self.active_voices.push(VstVoice::new(
                                note,
                                root_note,
                                step,
                                velocity,
                                VstAdsr::new(attack, decay, sustain, release, sample_rate),
                                lpf_cutoff,
                                hpf_cutoff,
                                granular_mode,
                                granular_speed * speed_multiplier,
                                loop_enabled,
                                start_percent,
                                end_percent,
                                loop_fade_ms,
                                release,
                                sample_rate,
                                pad_sr,
                                active_buf,
                                pad_ch,
                                crop_start,
                                crop_end,
                                reverse,
                            ));
                        }
                    }
                    GuiNoteEvent::NoteOff { note } => {
                        for voice in &mut self.active_voices {
                            if voice.note == note && !voice.is_stolen {
                                voice.envelope.release();
                            }
                        }
                    }
                }
            }
        }

        // 3. Process DAW MIDI events at this sample offset
        let mut next_event = context.next_event();
        let num_samples = buffer.samples();

        // (invert variable removed, reverse is declared above)

        for sample_idx in 0..num_samples {
            while let Some(event) = next_event {
                if event.timing() as usize != sample_idx {
                    break;
                }

                match event {
                    NoteEvent::NoteOn { note, velocity, .. } => {
                        if velocity < 0.001 {
                            // Treat NoteOn with 0 velocity as NoteOff
                            for voice in &mut self.active_voices {
                                if voice.note == note && !voice.is_stolen {
                                    voice.envelope.release();
                                }
                            }
                        } else {
                            if let Some(buf) = &self.local_pad_buffer {
                                let pitch_factor = 2.0f32.powf((note as f32 - root_note as f32) / 12.0);
                                let step = (pitch_factor * (pad_sr / sample_rate)) as f64;

                                // Prevent click on voice stealing/retriggering
                                for voice in &mut self.active_voices {
                                    if voice.note == note && !voice.is_stolen {
                                        voice.is_stolen = true;
                                        voice.envelope.release_fast(sample_rate);
                                    }
                                }

                                // Voice stealing if we exceed 16 voices
                                if self.active_voices.len() >= 16 {
                                    let mut best_candidate_idx = None;
                                    let mut lowest_gain = f32::MAX;
                                    
                                    for (idx, voice) in self.active_voices.iter().enumerate() {
                                        let gain = voice.envelope.current_gain;
                                        if voice.envelope.state == sampler::AdsrState::Release {
                                            let adjusted_gain = gain - 100.0;
                                            if adjusted_gain < lowest_gain {
                                                lowest_gain = adjusted_gain;
                                                best_candidate_idx = Some(idx);
                                            }
                                        } else if gain < lowest_gain {
                                            lowest_gain = gain;
                                            best_candidate_idx = Some(idx);
                                        }
                                    }
                                    
                                    if let Some(idx) = best_candidate_idx {
                                        self.active_voices.remove(idx);
                                    }
                                }

                                let active_buf = if reverse {
                                    self.local_reversed_buffer.as_deref().unwrap_or(buf)
                                } else {
                                    buf
                                };

                                self.active_voices.push(VstVoice::new(
                                    note,
                                    root_note,
                                    step,
                                    velocity,
                                    VstAdsr::new(attack, decay, sustain, release, sample_rate),
                                    lpf_cutoff,
                                    hpf_cutoff,
                                    granular_mode,
                                    granular_speed * speed_multiplier,
                                    loop_enabled,
                                    start_percent,
                                    end_percent,
                                    loop_fade_ms,
                                    release,
                                    sample_rate,
                                    pad_sr,
                                    active_buf,
                                    pad_ch,
                                    crop_start,
                                    crop_end,
                                    reverse,
                                ));
                            }
                        }
                    }
                    NoteEvent::NoteOff { note, .. } => {
                        for voice in &mut self.active_voices {
                            if voice.note == note && !voice.is_stolen {
                                voice.envelope.release();
                            }
                        }
                    }
                    NoteEvent::MidiPitchBend { value, .. } => {
                        self.pitch_bend = value;
                    }
                    _ => {}
                }

                next_event = context.next_event();
            }

            // Mix active voices for this sample frame
            let mut left_out = 0.0f32;
            let mut right_out = 0.0f32;

            let pitch_bend_semitones = (self.pitch_bend - 0.5) * 4.0;
            let bend_factor = 2.0f32.powf(pitch_bend_semitones / 12.0);

            if let Some(buf) = &self.local_pad_buffer {
                let mut i = 0;
                while i < self.active_voices.len() {
                    let voice = &mut self.active_voices[i];
                    
                    // Handle real-time direction toggle mapping
                    if voice.is_reversed != reverse {
                        voice.is_reversed = reverse;
                        let total_frames = if pad_ch > 0 { buf.len() / pad_ch } else { 0 };
                        if total_frames > 0 {
                            let old_start = voice.start_frame;
                            let old_end = voice.end_frame;
                            voice.start_frame = total_frames - old_end;
                            voice.end_frame = total_frames - old_start;
                            voice.playhead = (total_frames as f64 - voice.playhead).clamp(0.0, total_frames as f64);
                        }
                    }

                    let pitch_factor = 2.0f32.powf((voice.note as f32 - root_note as f32) / 12.0) * bend_factor;
                    voice.step = (pitch_factor * (pad_sr / sample_rate)) as f64;
                    voice.granular_speed = granular_speed * speed_multiplier * (pad_sr as f64 / sample_rate as f64);
                    
                    let active_buf = if voice.is_reversed {
                        self.local_reversed_buffer.as_deref().unwrap_or(buf)
                    } else {
                        buf
                    };

                    if let Some((l, r)) = voice.process_frame(active_buf, pad_ch, loop_enabled, volume, lpf_cutoff, hpf_cutoff, filter_env, sample_rate, pitch_bend_semitones) {
                        left_out += l;
                        right_out += r;
                        i += 1;
                    } else {
                        self.active_voices.remove(i);
                    }
                }
            }

            // Write output using buffer.as_slice()
            let outputs = buffer.as_slice();
            if mono {
                let mono_out = (left_out + right_out) * 0.5;
                if outputs.len() >= 2 {
                    outputs[0][sample_idx] = mono_out;
                    outputs[1][sample_idx] = mono_out;
                } else if outputs.len() == 1 {
                    outputs[0][sample_idx] = mono_out;
                }
            } else {
                if outputs.len() >= 2 {
                    outputs[0][sample_idx] = left_out;
                    outputs[1][sample_idx] = right_out;
                } else if outputs.len() == 1 {
                    outputs[0][sample_idx] = (left_out + right_out) * 0.5;
                }
            }
        }

        self.active_voice_count.store(self.active_voices.len() as u32, Ordering::Relaxed);

        // Populate playhead ratios for the GUI
        if let Ok(mut ratios) = self.playhead_ratios.try_lock() {
            ratios.clear();
            if let Some(buf) = &self.local_pad_buffer {
                let total_frames = if pad_ch > 0 { buf.len() / pad_ch } else { 0 };
                if total_frames > 0 {
                    let crop_start = f32::from_bits(self.crop_start_percent.load(Ordering::Relaxed));
                    let crop_end = f32::from_bits(self.crop_end_percent.load(Ordering::Relaxed));
                    for voice in &self.active_voices {
                        if !voice.is_stolen {
                            let playhead_pos = if voice.is_reversed {
                                total_frames as f64 - voice.playhead
                            } else {
                                voice.playhead
                            };
                            let ratio = (playhead_pos / total_frames as f64) as f32;
                            let orig_ratio = crop_start + ratio * (crop_end - crop_start);
                            ratios.push((voice.note, orig_ratio));
                        }
                    }
                }
            }
        }

        ProcessStatus::Normal
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        trace_log("PadSamplerVst::editor() - start");
        let params = self.params.clone();
        let pad_buffer = self.pad_buffer.clone();
        let pad_sr = self.pad_sample_rate.clone();
        let pad_ch = self.pad_channels.clone();
        let is_generating = self.is_generating.clone();
        let status_message = self.status_message.clone();
        let detected_bpm = self.detected_bpm.clone();
        let grid_offset = self.grid_offset.clone();

        let gui_note_queue = self.gui_note_queue.clone();
        let playhead_ratios = self.playhead_ratios.clone();

        let res = editor::create_editor(
            self.params.clone(),
            self.pad_buffer.clone(),
            self.pad_sample_rate.clone(),
            self.pad_channels.clone(),
            self.is_generating.clone(),
            status_message.clone(),
            self.active_voice_count.clone(),
            gui_note_queue,
            playhead_ratios,
            self.crop_start_percent.clone(),
            self.crop_end_percent.clone(),
            self.detected_bpm.clone(),
            self.host_bpm.clone(),
            self.grid_offset.clone(),
            move |path, raw_mode| {
                Self::trigger_generation_static(
                    path,
                    params.clone(),
                    pad_buffer.clone(),
                    pad_sr.clone(),
                    pad_ch.clone(),
                    is_generating.clone(),
                    status_message.clone(),
                    detected_bpm.clone(),
                    grid_offset.clone(),
                    raw_mode,
                );
            }
        );
        trace_log("PadSamplerVst::editor() - end");
        res
    }
}

impl Vst3Plugin for PadSamplerVst {
    const VST3_CLASS_ID: [u8; 16] = *b"PadSamplerVst3Pl"; // 16-byte unique identifier
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[
        Vst3SubCategory::Instrument,
        Vst3SubCategory::Synth,
    ];
}

nih_export_vst3!(PadSamplerVst);
