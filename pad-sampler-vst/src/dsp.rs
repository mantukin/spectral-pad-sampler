use std::fs::File;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::audio::SampleBuffer;
use rustfft::{FftPlanner, num_complex::Complex};
use rand::{Rng, SeedableRng, rngs::StdRng};

/// Decodes an audio file (using symphonia) to raw float channels:
/// Returns a tuple of (channels_samples, sample_rate, num_channels)
pub fn decode_audio(path: &str) -> Result<(Vec<Vec<f32>>, u32, u32), String> {
    let file = File::open(path).map_err(|e| format!("Failed to open file: {}", e))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = std::path::Path::new(path).extension().and_then(|s| s.to_str()) {
        hint.with_extension(ext);
    }
    
    let meta_opts = MetadataOptions::default();
    let fmt_opts = FormatOptions::default();
    
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &fmt_opts, &meta_opts)
        .map_err(|e| format!("Unrecognized audio format: {}", e))?;
        
    let mut format = probed.format;
    
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != symphonia::core::codecs::CODEC_TYPE_NULL && t.codec_params.sample_rate.is_some())
        .ok_or_else(|| "No audio track found in file".to_string())?;
        
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("Failed to create decoder: {}", e))?;
        
    let sample_rate = track.codec_params.sample_rate.ok_or_else(|| "Unknown sample rate".to_string())?;
    
    let mut samples: Vec<Vec<f32>> = Vec::new();
    let mut channels = 0;
    
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(e) => {
                return Err(format!("Decoder read error: {}", e));
            }
        };
        
        if packet.track_id() != track_id {
            continue;
        }
        
        let decoded = match decoder.decode(&packet) {
            Ok(buf) => buf,
            Err(Error::DecodeError(e)) => {
                return Err(format!("Decode error: {}", e));
            }
            Err(e) => {
                return Err(format!("Decode error: {}", e));
            }
        };
        
        if samples.is_empty() {
            let spec = decoded.spec();
            channels = spec.channels.count();
            if channels == 0 {
                return Err("No channels in audio specification".to_string());
            }
            samples = vec![Vec::new(); channels];
        }
        
        let spec = *decoded.spec();
        let num_frames = decoded.frames();
        let mut sample_buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        sample_buf.copy_interleaved_ref(decoded);
        let interleaved = sample_buf.samples();
        
        for i in 0..num_frames {
            for c in 0..channels {
                samples[c].push(interleaved[i * channels + c]);
            }
        }
    }
    
    if samples.is_empty() {
        return Err("No audio samples decoded".to_string());
    }
    
    Ok((samples, sample_rate, channels as u32))
}

/// Generates a periodic Hann window of size `fft_size`
pub fn generate_hann_window(fft_size: usize) -> Vec<f32> {
    let mut window = Vec::with_capacity(fft_size);
    for n in 0..fft_size {
        let val = 0.5 * (1.0 - (2.0 * std::f32::consts::PI * n as f32 / fft_size as f32).cos());
        window.push(val);
    }
    window
}

/// Returns the starting sample positions of each overlapping analysis frame
fn get_frame_positions(num_samples: usize, fft_size: usize, hop: usize) -> Vec<usize> {
    if hop == 0 {
        return vec![0];
    }
    if num_samples <= fft_size {
        return vec![0];
    }
    let mut positions = Vec::new();
    let mut pos = 0;
    while pos <= num_samples - fft_size {
        positions.push(pos);
        pos += hop;
    }
    if positions.is_empty() {
        positions.push(0);
    }
    positions
}

/// Extracts a frame of size `fft_size` at `pos`, padding with zeros if out of bounds
fn get_padded_frame(audio: &[f32], pos: usize, fft_size: usize) -> Vec<f32> {
    let mut frame = vec![0.0f32; fft_size];
    let len = audio.len();
    if pos < len {
        let available = len - pos;
        let copy_len = available.min(fft_size);
        frame[..copy_len].copy_from_slice(&audio[pos..pos + copy_len]);
    }
    frame
}

/// Applies the original-style spectral contrast shaping
fn apply_original_contrast(
    mag: &mut [f32],
    threshold: f32,
    boost_exp: f32,
    suppress_exp: f32,
) {
    if mag.is_empty() {
        return;
    }
    
    let mut peak = mag[0];
    let mut floor = mag[0];
    for &val in mag.iter().skip(1) {
        if val > peak {
            peak = val;
        }
        if val < floor {
            floor = val;
        }
    }
    
    if peak <= 0.0 || (peak - floor).abs() < 1e-30 {
        return;
    }
    
    let cutoff = peak * threshold;
    let denom_above = (peak - cutoff).max(1e-30);
    let denom_below = (cutoff - floor).max(1e-30);
    
    for val in mag.iter_mut() {
        let exponent = if *val > cutoff {
            1.0 + ((*val - cutoff) / denom_above) * (boost_exp - 1.0)
        } else {
            suppress_exp + ((*val - floor) / denom_below) * (1.0 - suppress_exp)
        };
        
        let max_val = val.max(1e-30);
        *val = max_val.powf(exponent);
    }
}

/// Calculates tonal frame weighting based on sorted magnitudes
fn calculate_frame_weight(
    mag: &[f32],
    tonal_threshold: f32,
    power: f32,
) -> f32 {
    let bins = mag.len();
    if bins == 0 {
        return 1.0;
    }
    
    let mut sorted_mag = mag.to_vec();
    sorted_mag.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    
    let top_count = (((1.0 - tonal_threshold) * bins as f32).floor() as usize)
        .max(1)
        .min(bins);
        
    let top_sum: f32 = sorted_mag[0..top_count].iter().sum();
    let top_mean = top_sum / top_count as f32;
    
    let full_sum: f32 = sorted_mag.iter().sum();
    let full_mean = full_sum / bins as f32;
    
    if full_mean > 1e-30 {
        (top_mean / full_mean).powf(power)
    } else {
        1.0
    }
}

/// Computes the average spectrum across all analysis frames
pub fn compute_average_spectrum(
    audio: &[Vec<f32>],
    _sample_rate: u32,
    fft_size: usize,
    analysis_hop: usize,
    mode: &str,
    contrast: bool,
    threshold: f32,
    boost_exp: f32,
    suppress_exp: f32,
    frame_weighting: bool,
    tonal_threshold: f32,
    frame_weight_power: f32,
) -> Result<Vec<Vec<f32>>, String> {
    if fft_size < 512 {
        return Err("Use an FFT size of at least 512. 8192 is the classic default.".to_string());
    }
    if analysis_hop == 0 {
        return Err("Analysis hop must be positive.".to_string());
    }
    
    let channels = audio.len();
    if channels == 0 {
        return Err("No audio channels to process.".to_string());
    }
    
    let num_samples = audio[0].len();
    let positions = get_frame_positions(num_samples, fft_size, analysis_hop);
    let n_bins = fft_size / 2 + 1;
    
    let mut acc = vec![vec![0.0f64; n_bins]; channels];
    let mut weights = vec![0.0f64; channels];
    let window = generate_hann_window(fft_size);
    
    let mut planner = FftPlanner::new();
    let fft = planner.plan_fft_forward(fft_size);
    
    for pos in positions {
        for c in 0..channels {
            let frame = get_padded_frame(&audio[c], pos, fft_size);
            
            let mut fft_buffer: Vec<Complex<f32>> = frame
                .iter()
                .zip(window.iter())
                .map(|(&x, &w)| Complex::new(x * w, 0.0))
                .collect();
                
            fft.process(&mut fft_buffer);
            
            let mut mag = vec![0.0f32; n_bins];
            for bin in 0..n_bins {
                mag[bin] = fft_buffer[bin].norm() / fft_size as f32;
            }
            
            let frame_weight = if frame_weighting {
                calculate_frame_weight(&mag, tonal_threshold, frame_weight_power) as f64
            } else {
                1.0f64
            };
            
            if contrast {
                apply_original_contrast(&mut mag, threshold, boost_exp, suppress_exp);
            }
            
            if mode == "rms" {
                for bin in 0..n_bins {
                    acc[c][bin] += (mag[bin] as f64).powi(2) * frame_weight;
                }
            } else {
                for bin in 0..n_bins {
                    acc[c][bin] += mag[bin] as f64 * frame_weight;
                }
            }
            weights[c] += frame_weight;
        }
    }
    
    let mut avg_mag = vec![vec![0.0f32; n_bins]; channels];
    for c in 0..channels {
        let w = weights[c].max(1e-30);
        if mode == "rms" {
            for bin in 0..n_bins {
                avg_mag[c][bin] = (acc[c][bin] / w).sqrt() as f32;
            }
        } else {
            for bin in 0..n_bins {
                avg_mag[c][bin] = (acc[c][bin] / w) as f32;
            }
        }
    }
    
    Ok(avg_mag)
}

/// Synthesizes a new audio buffer using randomized phase synthesis
pub fn synthesize_from_average(
    avg_mag: &[Vec<f32>],
    sample_rate: u32,
    fft_size: usize,
    synthesis_hop: usize,
    duration: f32,
    fade: f32,
    seed: Option<u64>,
) -> Result<Vec<Vec<f32>>, String> {
    if synthesis_hop == 0 {
        return Err("Synthesis hop must be positive.".to_string());
    }
    
    let channels = avg_mag.len();
    if channels == 0 {
        return Err("No channels to synthesize.".to_string());
    }
    
    let target_len = (((duration * sample_rate as f32).round() as usize).max(1)) as usize;
    
    // Loop crossfade length (2.0s, capped at duration / 5) to make the pad loop seamlessly
    let crossfade_sec = if fade == 0.0 { 2.0f32.min(duration / 5.0) } else { 0.0f32 };
    let crossfade_len = (crossfade_sec * sample_rate as f32).round() as usize;
    let synth_len = target_len + crossfade_len;
    
    let mut out = vec![vec![0.0f64; synth_len]; channels];
    let window = generate_hann_window(fft_size);
    
    let mut positions = Vec::new();
    let synthesis_hop_isize = synthesis_hop as isize;
    let fft_size_isize = fft_size as isize;
    let synth_len_isize = synth_len as isize;
    
    let mut pos = -fft_size_isize;
    while pos < synth_len_isize {
        positions.push(pos);
        pos += synthesis_hop_isize;
    }
    if positions.is_empty() {
        positions.push(0);
    }
    
    let n_bins = fft_size / 2 + 1;
    let mut planner = FftPlanner::new();
    let fft_inverse = planner.plan_fft_inverse(fft_size);
    
    let mut rng = if let Some(s) = seed {
        StdRng::seed_from_u64(s)
    } else {
        StdRng::from_entropy()
    };
    
    for pos in positions {
        for c in 0..channels {
            let mut spec = vec![Complex::new(0.0, 0.0); n_bins];
            for bin in 0..n_bins {
                let phase = if bin == 0 || (fft_size % 2 == 0 && bin == n_bins - 1) {
                    0.0
                } else {
                    rng.gen_range(0.0..(2.0 * std::f32::consts::PI))
                };
                let mag = avg_mag[c][bin];
                spec[bin] = Complex::new(mag * phase.cos(), mag * phase.sin());
            }
            
            let mut full_spec = vec![Complex::new(0.0, 0.0); fft_size];
            full_spec[0] = spec[0];
            for i in 1..fft_size / 2 {
                full_spec[i] = spec[i];
                full_spec[fft_size - i] = spec[i].conj();
            }
            if fft_size % 2 == 0 {
                full_spec[fft_size / 2] = spec[fft_size / 2];
            }
            
            fft_inverse.process(&mut full_spec);
            
            // Scaled by 1/fft_size (for IFFT normalization) and 1/fft_size (for author style division)
            let factor = 1.0f32 / (fft_size as f32 * fft_size as f32);
            
            let start = pos.max(0);
            let end = (pos + fft_size_isize).min(synth_len_isize);
            if start < end {
                for i in start..end {
                    let frame_idx = (i - pos) as usize;
                    let frame_val = full_spec[frame_idx].re * factor;
                    out[c][i as usize] += (frame_val * window[frame_idx]) as f64;
                }
            }
        }
    }
    
    // Crossfade the tail back into the beginning for seamless looping
    if crossfade_len > 0 {
        for c in 0..channels {
            for i in 0..crossfade_len {
                let t = i as f64 / crossfade_len as f64;
                out[c][i] = (out[c][i] * t) + (out[c][target_len + i] * (1.0 - t));
            }
        }
    }
    
    let fade_len = ((fade * sample_rate as f32).round() as usize).min(target_len / 2);
    if fade_len > 0 && fade > 0.0 {
        for c in 0..channels {
            for i in 0..fade_len {
                let fade_in = i as f64 / fade_len as f64;
                out[c][i] *= fade_in;
                
                let fade_out = 1.0 - (i as f64 / fade_len as f64);
                out[c][target_len - fade_len + i] *= fade_out;
            }
        }
    }
    
    let mut peak = 0.0f64;
    for c in 0..channels {
        for i in 0..target_len {
            let val = out[c][i].abs();
            if val > peak {
                peak = val;
            }
        }
    }
    
    let target_peak = 10.0f64.powf(-1.0 / 20.0);
    let norm_factor = if peak > 1e-30 {
        target_peak / peak
    } else {
        1.0
    };
    
    let mut out_f32 = vec![vec![0.0f32; target_len]; channels];
    for c in 0..channels {
        for i in 0..target_len {
            let mut val = out[c][i] * norm_factor;
            if val > 1.0 {
                val = 1.0;
            } else if val < -1.0 {
                val = -1.0;
            }
            out_f32[c][i] = val as f32;
        }
    }
    
    Ok(out_f32)
}

/// Parses the filename for a potential BPM value (between 50 and 220).
pub fn parse_bpm_from_filename(filename: &str) -> Option<f32> {
    let chars: Vec<char> = filename.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            let num_str: String = chars[start..i].iter().collect();
            if let Ok(val) = num_str.parse::<f32>() {
                if val >= 50.0 && val <= 220.0 {
                    let mut is_bpm = false;
                    
                    // Check suffix (e.g. 120bpm)
                    if i + 2 < chars.len() {
                        let suffix: String = chars[i..(i + 3).min(chars.len())].iter().collect();
                        if suffix.to_lowercase() == "bpm" {
                            is_bpm = true;
                        }
                    }
                    // Check prefix (e.g. bpm120)
                    if start >= 3 {
                        let prefix: String = chars[(start - 3)..start].iter().collect();
                        if prefix.to_lowercase() == "bpm" {
                            is_bpm = true;
                        }
                    }
                    
                    // Also check if surrounded by non-alphabetic characters (e.g. loop_120.wav)
                    let prev_ok = start == 0 || !chars[start - 1].is_ascii_alphabetic();
                    let next_ok = i == chars.len() || !chars[i].is_ascii_alphabetic();
                    
                    if is_bpm || (prev_ok && next_ok) {
                        return Some(val);
                    }
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

const MEL_MODEL_BYTES: &[u8] = include_bytes!("../../models/mel_spectrogram.onnx");
const BEAT_MODEL_BYTES: &[u8] = include_bytes!("../../models/beat_this_small.onnx");

fn resample_to_22050(samples: &[f32], source_sr: u32) -> Vec<f32> {
    let target_sr = 22050.0f64;
    let ratio = source_sr as f64 / target_sr;
    let target_len = (samples.len() as f64 / ratio).round() as usize;
    let mut out = Vec::with_capacity(target_len);
    for i in 0..target_len {
        let src_index = i as f64 * ratio;
        let idx = src_index.floor() as usize;
        let frac = src_index - idx as f64;
        if idx + 1 < samples.len() {
            let val = samples[idx] * (1.0 - frac as f32) + samples[idx + 1] * frac as f32;
            out.push(val);
        } else if idx < samples.len() {
            out.push(samples[idx]);
        }
    }
    out
}

fn get_temp_model_paths() -> Result<(std::path::PathBuf, std::path::PathBuf), String> {
    let temp_dir = std::env::temp_dir().join("pad-sampler-models");
    std::fs::create_dir_all(&temp_dir).map_err(|e| e.to_string())?;

    let mel_path = temp_dir.join("mel_spectrogram.onnx");
    let beat_path = temp_dir.join("beat_this_small.onnx");

    if !mel_path.exists() || std::fs::metadata(&mel_path).map(|m| m.len()).unwrap_or(0) != MEL_MODEL_BYTES.len() as u64 {
        std::fs::write(&mel_path, MEL_MODEL_BYTES).map_err(|e| e.to_string())?;
    }
    if !beat_path.exists() || std::fs::metadata(&beat_path).map(|m| m.len()).unwrap_or(0) != BEAT_MODEL_BYTES.len() as u64 {
        std::fs::write(&beat_path, BEAT_MODEL_BYTES).map_err(|e| e.to_string())?;
    }

    // Explicit existence checks:
    if !mel_path.exists() {
        return Err(format!("Extracted mel spectrogram model file does not exist at {:?}", mel_path));
    }
    if !beat_path.exists() {
        return Err(format!("Extracted beat tracker model file does not exist at {:?}", beat_path));
    }

    Ok((beat_path, mel_path))
}

/// Detects the BPM and first beat offset (in seconds) of a decoded audio buffer using AI beat-tracking.
pub fn detect_bpm_and_offset(samples: &[Vec<f32>], sample_rate: u32) -> Option<(f32, f32)> {
    if samples.is_empty() || samples[0].is_empty() {
        return None;
    }
    
    let channels = samples.len();
    let num_samples = samples[0].len();
    
    let mut mono = vec![0.0f32; num_samples];
    for i in 0..num_samples {
        let mut sum = 0.0f32;
        for c in 0..channels {
            sum += samples[c][i];
        }
        mono[i] = sum / channels as f32;
    }
    
    let resampled = if sample_rate != 22050 {
        resample_to_22050(&mono, sample_rate)
    } else {
        mono
    };
    
    let (beat_path, mel_path) = match get_temp_model_paths() {
        Ok(paths) => paths,
        Err(e) => {
            eprintln!("Error extracting temp models: {}", e);
            return None;
        }
    };
    
    if !beat_path.exists() || !mel_path.exists() {
        eprintln!("Model files do not exist on disk after extraction!");
        return None;
    }
    
    let mut bt = match beat_this::BeatThis::new(&beat_this::RtenRuntime, &mel_path, &beat_path) {
        Ok(tracker) => tracker,
        Err(e) => {
            eprintln!("Error initializing BeatThis: {}", e);
            return None;
        }
    };
    
    match bt.analyze_audio(&resampled, 22050) {
        Ok(analysis) => {
            let bpm = beat_this::calculate_bpm(&analysis)?;
            let first_beat = analysis.beats.first().copied().unwrap_or(0.0);
            Some((bpm, first_beat))
        }
        Err(e) => {
            eprintln!("Error running beat tracker: {}", e);
            None
        }
    }
}

/// Detects the BPM of a decoded audio buffer using AI beat-tracking.
#[allow(dead_code)]
pub fn detect_bpm(samples: &[Vec<f32>], sample_rate: u32) -> Option<f32> {
    detect_bpm_and_offset(samples, sample_rate).map(|(bpm, _)| bpm)
}

/// Hybrid estimation: Filename parsing first, then AI beat tracking, returning both BPM and offset.
pub fn estimate_bpm_and_offset(path: &str, samples: &[Vec<f32>], sample_rate: u32) -> (f32, f32) {
    let filename = std::path::Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(path);
        
    let parsed_bpm = parse_bpm_from_filename(filename);
    
    if let Some((detected_bpm, offset)) = detect_bpm_and_offset(samples, sample_rate) {
        let final_bpm = parsed_bpm.unwrap_or(detected_bpm);
        return (final_bpm, offset);
    }
    
    (parsed_bpm.unwrap_or(120.0), 0.0)
}

/// Hybrid estimation: Filename parsing first, then envelope autocorrelation, fallback to 120.
#[allow(dead_code)]
pub fn estimate_bpm(path: &str, samples: &[Vec<f32>], sample_rate: u32) -> f32 {
    estimate_bpm_and_offset(path, samples, sample_rate).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hann_window() {
        let size = 8;
        let window = generate_hann_window(size);
        assert_eq!(window.len(), size);
        // Hann window should be symmetric for periodic window:
        // indices 0 and 8 (if we had it) would be 0.
        // n = 0: 0.5 * (1 - cos(0)) = 0.0
        assert_eq!(window[0], 0.0);
        // n = 4: 0.5 * (1 - cos(pi)) = 1.0
        assert!((window[4] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn test_fft_rfft_roundtrip() {
        let fft_size = 16;
        let mut planner = FftPlanner::new();
        let fft_forward = planner.plan_fft_forward(fft_size);
        let fft_inverse = planner.plan_fft_inverse(fft_size);

        // Create a test signal
        let input: Vec<f32> = (0..fft_size).map(|i| (i as f32 * 0.1).sin()).collect();

        // Forward Complex FFT
        let mut spec: Vec<Complex<f32>> = input.iter().map(|&x| Complex::new(x, 0.0)).collect();
        fft_forward.process(&mut spec);

        // Keep first N/2 + 1 elements
        let n_bins = fft_size / 2 + 1;
        let spec_half = spec[0..n_bins].to_vec();

        // Reconstruct conjugate-symmetric spectrum
        let mut full_spec = vec![Complex::new(0.0, 0.0); fft_size];
        full_spec[0] = spec_half[0];
        for i in 1..fft_size / 2 {
            full_spec[i] = spec_half[i];
            full_spec[fft_size - i] = spec_half[i].conj();
        }
        if fft_size % 2 == 0 {
            full_spec[fft_size / 2] = spec_half[fft_size / 2];
        }

        // Check that reconstructed spectrum matches original complex spectrum
        for i in 0..fft_size {
            assert!((full_spec[i].re - spec[i].re).abs() < 1e-5);
            assert!((full_spec[i].im - spec[i].im).abs() < 1e-5);
        }

        // Inverse Complex FFT
        fft_inverse.process(&mut full_spec);

        // Normalize
        let output: Vec<f32> = full_spec.iter().map(|c| c.re / fft_size as f32).collect();

        // Check roundtrip reconstruction error
        for i in 0..fft_size {
            assert!((output[i] - input[i]).abs() < 1e-5);
        }
    }

    #[test]
    fn test_spectral_contrast() {
        let mut mag = vec![0.1f32, 0.5, 0.9, 0.3, 0.2];
        // peak is 0.9, floor is 0.1
        apply_original_contrast(&mut mag, 0.3, 1.0, 1.5);
        
        // Output should not contain NaN or Inf
        for &val in &mag {
            assert!(val.is_finite());
            assert!(val >= 0.0);
        }
    }

    #[test]
    fn test_averaging_logic() {
        let audio = vec![vec![0.5f32; 1000]];
        let avg = compute_average_spectrum(
            &audio,
            44100,
            512,
            128,
            "mean",
            true,
            0.3,
            1.0,
            1.5,
            true,
            0.5,
            3.0,
        ).unwrap();

        assert_eq!(avg.len(), 1);
        assert_eq!(avg[0].len(), 257); // 512 / 2 + 1
        for &val in &avg[0] {
            assert!(val.is_finite());
        }
    }

    #[test]
    fn test_parse_bpm_from_filename() {
        assert_eq!(parse_bpm_from_filename("loop_120_bpm.wav"), Some(120.0));
        assert_eq!(parse_bpm_from_filename("drum-loop-95bpm-key-c.wav"), Some(95.0));
        assert_eq!(parse_bpm_from_filename("pad_140.wav"), Some(140.0));
        assert_eq!(parse_bpm_from_filename("synth_10_sec.wav"), None);
    }

    #[test]
    fn test_detect_bpm_synthetic() {
        // Generate a synthetic pulse train representing 120 BPM at 44100 Hz
        // 120 BPM = 2 beats per second = one pulse every 22050 samples
        let sample_rate = 44100;
        let beat_interval = 22050;
        let mut samples = vec![vec![0.0f32; beat_interval * 6]];
        
        // Add sharp pulses
        for beat in 0..6 {
            let idx = beat * beat_interval;
            // Pulse of 100 samples
            for j in 0..100 {
                if idx + j < samples[0].len() {
                    samples[0][idx + j] = 1.0;
                }
            }
        }
        
        let detected = detect_bpm(&samples, sample_rate);
        assert!(detected.is_some());
        let bpm = detected.unwrap();
        // Should be very close to 120
        assert!((bpm - 120.0).abs() < 5.0, "Expected ~120, got {}", bpm);
    }

    #[test]
    fn test_detect_bpm_real_file() {
        let path = "E:/GoogleDrive/My_scripts/My_apps/reverberated_average_pads/pad-sampler-vst/test/beat-89BPM.wav";
        if std::path::Path::new(path).exists() {
            let (samples, sample_rate, _channels) = decode_audio(path).unwrap();
            let bpm = detect_bpm(&samples, sample_rate);
            println!("\n>>> Real file detected BPM: {:?} <<<\n", bpm);
            assert!(bpm.is_some());
            let bpm_val = bpm.unwrap();
            assert!((bpm_val - 89.0).abs() < 1.0, "Expected ~89.0, got {}", bpm_val);
        }
    }

    #[test]
    fn test_detect_bpm_mp3() {
        let path = "E:/GoogleDrive/My_scripts/My_apps/reverberated_average_pads/pad-sampler-vst/test/Top_of_the_Hour.mp3";
        if std::path::Path::new(path).exists() {
            let (samples, sample_rate, _channels) = decode_audio(path).unwrap();
            let bpm = detect_bpm(&samples, sample_rate);
            println!("\n>>> MP3 file detected BPM: {:?} <<<\n", bpm);
            assert!(bpm.is_some());
            let bpm_val = bpm.unwrap();
            assert!((bpm_val - 120.0).abs() < 2.0, "Expected ~120.0, got {}", bpm_val);
        }
    }
}
