use ssstretch::Stretch;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AdsrState {
    Attack,
    Decay,
    Sustain,
    Release,
    Finished,
}

pub struct VstAdsr {
    attack_samples: f32,
    decay_samples: f32,
    sustain_level: f32,
    release_samples: f32,
    
    pub state: AdsrState,
    pub current_gain: f32,
    release_start_gain: f32,
    
    current_sample: usize,
    release_start_sample: usize,
}

impl VstAdsr {
    pub fn new(attack_sec: f32, decay_sec: f32, sustain_level: f32, release_sec: f32, sample_rate: f32) -> Self {
        Self {
            attack_samples: attack_sec * sample_rate,
            decay_samples: decay_sec * sample_rate,
            sustain_level: sustain_level.clamp(0.0, 1.0),
            release_samples: release_sec * sample_rate,
            state: AdsrState::Attack,
            current_gain: 0.0,
            release_start_gain: 0.0,
            current_sample: 0,
            release_start_sample: 0,
        }
    }

    pub fn next_sample(&mut self) -> f32 {
        match self.state {
            AdsrState::Attack => {
                if self.attack_samples <= 1.0 {
                    self.state = AdsrState::Decay;
                    self.current_gain = 1.0;
                } else if self.current_sample as f32 >= self.attack_samples {
                    self.state = AdsrState::Decay;
                    self.current_gain = 1.0;
                } else {
                    self.current_gain = self.current_sample as f32 / self.attack_samples;
                }
            }
            AdsrState::Decay => {
                let decay_start = self.attack_samples.max(0.0) as usize;
                let samples_in_decay = self.current_sample.saturating_sub(decay_start) as f32;
                if self.decay_samples <= 1.0 || samples_in_decay >= self.decay_samples {
                    self.state = AdsrState::Sustain;
                    self.current_gain = self.sustain_level;
                } else {
                    let t = samples_in_decay / self.decay_samples;
                    self.current_gain = 1.0 - (1.0 - self.sustain_level) * t;
                }
            }
            AdsrState::Sustain => {
                self.current_gain = self.sustain_level;
            }
            AdsrState::Release => {
                let samples_in_release = self.current_sample.saturating_sub(self.release_start_sample) as f32;
                if self.release_samples <= 10.0 || samples_in_release >= self.release_samples {
                    self.state = AdsrState::Finished;
                    self.current_gain = 0.0;
                } else {
                    // Smooth exponential release: tau = release_samples / 4.0
                    let tau = self.release_samples / 4.0;
                    let exp_gain = self.release_start_gain * (-samples_in_release / tau).exp();
                    // Linear fade multiplier to ensure gain goes smoothly to exactly 0.0 at the end
                    let linear_fade = 1.0 - (samples_in_release / self.release_samples);
                    self.current_gain = exp_gain * linear_fade.max(0.0);
                }
            }
            AdsrState::Finished => {
                self.current_gain = 0.0;
            }
        }
        
        self.current_sample += 1;
        self.current_gain
    }

    pub fn release(&mut self) {
        if self.state != AdsrState::Release && self.state != AdsrState::Finished {
            self.state = AdsrState::Release;
            self.release_start_sample = self.current_sample;
            self.release_start_gain = self.current_gain;
        }
    }

    pub fn release_fast(&mut self, sample_rate: f32) {
        if self.state != AdsrState::Release && self.state != AdsrState::Finished {
            self.state = AdsrState::Release;
            self.release_start_sample = self.current_sample;
            self.release_start_gain = self.current_gain;
            self.release_samples = 0.015 * sample_rate; // 15ms fade-out
        }
    }

    pub fn is_finished(&self) -> bool {
        self.state == AdsrState::Finished
    }
}

#[inline(always)]
fn interpolate_hermite(y0: f32, y1: f32, y2: f32, y3: f32, f: f32) -> f32 {
    let c0 = y1;
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * f + c2) * f + c1) * f + c0
}

pub struct VstVoice {
    pub note: u8,
    pub root_note: u8,
    pub playhead: f64,
    pub step: f64,
    pub velocity: f32,
    pub envelope: VstAdsr,
    pub is_stolen: bool,
    
    // Filter state (4-pole LP and HP cascades)
    pub filter_lp_l: [f32; 4],
    pub filter_lp_r: [f32; 4],
    pub filter_hp_lp_l: [f32; 4],
    pub filter_hp_lp_r: [f32; 4],
    
    // Smoothed values
    pub smoothed_lpf: f32,
    pub smoothed_hpf: f32,

    // Range constraints
    pub start_frame: usize,
    pub end_frame: usize,
    pub loop_fade_samples: usize,
    pub no_loop_release_fade_frames: usize,

    // Signalsmith Stretch state
    pub granular_mode: bool,
    pub stretcher: Option<Stretch>,
    pub output_queue: Vec<Vec<f32>>,
    pub output_read_idx: usize,
    pub granular_speed: f64,
    pub smoothed_speed: f64,
    pub frames_processed: usize,
    pub sr_correction_semitones: f32,
    pub is_reversed: bool,
}

impl VstVoice {
    pub fn new(
        note: u8,
        root_note: u8,
        step: f64,
        velocity: f32,
        envelope: VstAdsr,
        initial_lpf: f32,
        initial_hpf: f32,
        granular_mode: bool,
        granular_speed: f64,
        loop_enabled: bool,
        start_percent: f32,
        end_percent: f32,
        loop_fade_ms: f32,
        release_sec: f32,
        sample_rate: f32,
        pad_sample_rate: f32,
        buffer: &[f32],
        channels: usize,
        crop_start: f32,
        crop_end: f32,
        is_reversed: bool,
    ) -> Self {
        let total_frames = if channels > 0 { buffer.len() / channels } else { 0 };
        
        let mapped_start = if crop_end > crop_start {
            ((start_percent - crop_start) / (crop_end - crop_start)).clamp(0.0, 1.0)
        } else {
            start_percent
        };
        let mapped_end = if crop_end > crop_start {
            ((end_percent - crop_start) / (crop_end - crop_start)).clamp(0.0, 1.0)
        } else {
            end_percent
        };
        
        let start_frame = (mapped_start * total_frames as f32) as usize;
        let end_frame = (mapped_end * total_frames as f32) as usize;
        
        let start_frame = start_frame.min(total_frames);
        let end_frame = end_frame.min(total_frames).max(start_frame + 1);

        let (start_frame, end_frame) = if is_reversed {
            (total_frames - end_frame, total_frames - start_frame)
        } else {
            (start_frame, end_frame)
        };

        let loop_fade_samples = (loop_fade_ms * sample_rate / 1000.0) as usize;
        let no_loop_release_fade_frames = (release_sec * sample_rate).round() as usize;

        let mut stretcher = None;
        let mut output_queue = vec![Vec::new(); channels];
        let mut output_read_idx = 0;

        let sr_ratio = pad_sample_rate as f64 / sample_rate as f64;
        let sr_correction_semitones = 12.0 * (sample_rate / pad_sample_rate).log2();
        let scaled_speed = granular_speed * sr_ratio;
        
        let mut playhead = start_frame as f64;

        if granular_mode && channels > 0 {
            let mut s = Stretch::new();
            s.preset_cheaper(channels as i32, sample_rate);
            
            // Set initial pitch transpose
            let initial_semitones = (note as f32 - root_note as f32) - sr_correction_semitones;
            s.set_transpose_semitones(initial_semitones, None);

            // 1. Prime the history buffer using seek_vec
            let seek_samples = (s.block_samples() + s.interval_samples()) as usize;
            if seek_samples > 0 {
                let mut pr_input = vec![vec![0.0f32; seek_samples]; channels];
                for i in 0..seek_samples {
                    let frame_idx = if start_frame >= seek_samples {
                        Some(start_frame - seek_samples + i)
                    } else if loop_enabled {
                        let loop_len = end_frame - start_frame;
                        if loop_len > 0 {
                            let offset = seek_samples - i;
                            let wrapped_offset = offset % loop_len;
                            if wrapped_offset == 0 {
                                Some(start_frame)
                            } else {
                                Some(end_frame - wrapped_offset)
                            }
                        } else {
                            Some(0)
                        }
                    } else {
                        let target_idx = start_frame as isize - seek_samples as isize + i as isize;
                        if target_idx >= 0 {
                            Some(target_idx as usize)
                        } else {
                            None
                        }
                    };
                    for c in 0..channels {
                        let val = if let Some(f_idx) = frame_idx {
                            let idx = f_idx * channels + c;
                            if idx < buffer.len() {
                                buffer[idx]
                            } else {
                                0.0
                            }
                        } else {
                            0.0
                        };
                        pr_input[c][i] = val;
                    }
                }
                s.seek_vec(&pr_input, seek_samples as i32, scaled_speed);
            }

            // 2. Discard the startup latency
            let input_lat = s.input_latency() as f64;
            let output_lat = s.output_latency() as f64;
            let discard_target = (output_lat + input_lat / scaled_speed.max(0.01)) as usize;
            
            let out_size = 256;
            let mut temp_queue = vec![Vec::new(); channels];
            let loop_len = end_frame.saturating_sub(start_frame);
            
            while temp_queue[0].len() < discard_target {
                let next_playhead = playhead + out_size as f64 * scaled_speed.max(0.01);
                let chunk_size = next_playhead.round() as usize - playhead.round() as usize;
                
                let mut input_chunk = vec![vec![0.0f32; chunk_size]; channels];
                for i in 0..chunk_size {
                    let mut idx = (playhead + i as f64).round() as usize;
                    if loop_enabled && loop_len > 0 {
                        if idx >= end_frame {
                            idx = start_frame + (idx - end_frame) % loop_len;
                        }
                    } else {
                        if idx >= end_frame {
                            continue;
                        }
                    }
                    for c in 0..channels {
                        let sample_idx = idx * channels + c;
                        input_chunk[c][i] = if sample_idx < buffer.len() {
                            buffer[sample_idx]
                        } else {
                            0.0
                        };
                    }
                }
                playhead = next_playhead;
                if loop_enabled && loop_len > 0 {
                    if playhead >= end_frame as f64 {
                        let diff = playhead - end_frame as f64;
                        playhead = start_frame as f64 + diff.rem_euclid(loop_len as f64);
                    }
                }
                
                let mut output_chunk = vec![vec![0.0f32; out_size]; channels];
                s.process_vec(&input_chunk, chunk_size as i32, &mut output_chunk, out_size as i32);
                
                for c in 0..channels {
                    temp_queue[c].extend_from_slice(&output_chunk[c]);
                }
            }
            
            for c in 0..channels {
                if temp_queue[c].len() > discard_target {
                    output_queue[c] = temp_queue[c][discard_target..].to_vec();
                }
            }
            
            stretcher = Some(s);
            output_read_idx = 0;
        }

        Self {
            note,
            root_note,
            playhead,
            step,
            velocity,
            envelope,
            filter_lp_l: [0.0; 4],
            filter_lp_r: [0.0; 4],
            filter_hp_lp_l: [0.0; 4],
            filter_hp_lp_r: [0.0; 4],
            smoothed_lpf: initial_lpf,
            smoothed_hpf: initial_hpf,
            is_stolen: false,
            start_frame,
            end_frame,
            loop_fade_samples,
            no_loop_release_fade_frames,
            granular_mode,
            stretcher,
            output_queue,
            output_read_idx,
            granular_speed: scaled_speed,
            smoothed_speed: scaled_speed,
            frames_processed: 0,
            sr_correction_semitones,
            is_reversed,
        }
    }



    fn get_sample_at(&self, p: f64, c: usize, buffer: &[f32], channels: usize, loop_enabled: bool) -> f32 {
        let buf_len = buffer.len();
        if buf_len == 0 {
            return 0.0;
        }
        let ch = channels;
        let start_frame = self.start_frame;
        let end_frame = self.end_frame;
        let loop_len = end_frame.saturating_sub(start_frame);
        if loop_len == 0 {
            return 0.0;
        }

        let max_frames = end_frame as f64;
        if p >= max_frames {
            return 0.0;
        }

        let idx = p.floor() as usize;
        let f = (p - p.floor()) as f32;

        if ch == 2 {
            let frame0 = if idx > start_frame {
                idx - 1
            } else if loop_enabled {
                end_frame.saturating_sub(1)
            } else {
                start_frame
            };
            let frame1 = idx;
            let frame2 = if idx + 1 < end_frame {
                idx + 1
            } else if loop_enabled {
                start_frame
            } else {
                idx
            };
            let frame3 = if idx + 2 < end_frame {
                idx + 2
            } else if loop_enabled {
                start_frame + (idx + 2 - end_frame) % loop_len
            } else {
                end_frame.saturating_sub(1)
            };

            let y0 = buffer[frame0 * 2 + c];
            let y1 = buffer[frame1 * 2 + c];
            let y2 = buffer[frame2 * 2 + c];
            let y3 = buffer[frame3 * 2 + c];

            interpolate_hermite(y0, y1, y2, y3, f)
        } else {
            let frame0 = if idx > start_frame {
                idx - 1
            } else if loop_enabled {
                end_frame.saturating_sub(1)
            } else {
                start_frame
            };
            let frame1 = idx;
            let frame2 = if idx + 1 < end_frame {
                idx + 1
            } else if loop_enabled {
                start_frame
            } else {
                idx
            };
            let frame3 = if idx + 2 < end_frame {
                idx + 2
            } else if loop_enabled {
                start_frame + (idx + 2 - end_frame) % loop_len
            } else {
                end_frame.saturating_sub(1)
            };

            let y0 = buffer[frame0];
            let y1 = buffer[frame1];
            let y2 = buffer[frame2];
            let y3 = buffer[frame3];

            interpolate_hermite(y0, y1, y2, y3, f)
        }
    }

    fn get_sample_looped(&self, p: f64, c: usize, buffer: &[f32], channels: usize, loop_enabled: bool) -> f32 {
        let start_frame = self.start_frame;
        let end_frame = self.end_frame;
        let loop_len = end_frame.saturating_sub(start_frame);

        if loop_len == 0 || buffer.is_empty() {
            return 0.0;
        }

        let mut p = p;
        if loop_enabled {
            let start = start_frame as f64;
            let end = end_frame as f64;
            let fade_len = self.loop_fade_samples.min(loop_len / 4);
            if p >= end {
                let playable_len = (loop_len - fade_len).max(1) as f64;
                p = start + fade_len as f64 + (p - end).rem_euclid(playable_len);
            } else if p < start {
                p = start;
            }

            // Apply loop crossfade
            if fade_len > 0 && p >= end - fade_len as f64 {
                let x = ((end - p) / fade_len as f64).clamp(0.0, 1.0);
                let g_out = (x * std::f64::consts::FRAC_PI_2).sin();
                let g_in = ((1.0 - x) * std::f64::consts::FRAC_PI_2).sin();
                let p_start = start + (p - (end - fade_len as f64));

                let val_out = self.get_sample_at(p, c, buffer, channels, loop_enabled);
                let val_in = self.get_sample_at(p_start, c, buffer, channels, loop_enabled);
                return val_out * g_out as f32 + val_in * g_in as f32;
            }
        } else {
            p = p.clamp(start_frame as f64, (end_frame - 1) as f64);
        }

        self.get_sample_at(p, c, buffer, channels, loop_enabled)
    }

    fn no_loop_end_fade_gain(&self, p: f64, advance_per_frame: f64, loop_enabled: bool) -> f32 {
        if loop_enabled || self.no_loop_release_fade_frames == 0 {
            return 1.0;
        }

        let frames_to_end = self.end_frame as f64 - p;
        if frames_to_end <= 0.0 {
            return 0.0;
        }

        let output_frames_to_end = frames_to_end / advance_per_frame.abs().max(0.01);
        let fade_frames = self.no_loop_release_fade_frames as f64;
        if output_frames_to_end >= fade_frames {
            return 1.0;
        }

        let remaining = (output_frames_to_end / fade_frames).clamp(0.0, 1.0);
        let elapsed = 1.0 - remaining;
        let curve = 4.0f64;
        let floor = (-curve).exp();
        ((-(curve * elapsed)).exp() - floor).max(0.0) as f32 / (1.0 - floor) as f32
    }


    /// Processes a single sample frame, returning (left_sample, right_sample).
    /// If the voice finishes playing, returns None.
    pub fn process_frame(
        &mut self,
        buffer: &[f32],
        channels: usize,
        loop_enabled: bool,
        volume: f32,
        target_lpf: f32,
        target_hpf: f32,
        env_amount: f32,
        sample_rate: f32,
        pitch_bend_semitones: f32,
    ) -> Option<(f32, f32)> {
        self.frames_processed += 1;
        let env_gain = self.envelope.next_sample();
        if self.envelope.is_finished() {
            return None;
        }

        let buf_len = buffer.len();
        if buf_len == 0 {
            return None;
        }

        // Parameter smoothing (10ms time constant)
        let smooth_coeff = 0.005f32;
        self.smoothed_lpf += smooth_coeff * (target_lpf - self.smoothed_lpf);
        self.smoothed_hpf += smooth_coeff * (target_hpf - self.smoothed_hpf);

        // Apply Envelope Modulation to LPF & HPF Cutoffs (Additive / Opening)
        let modulated_lpf = self.smoothed_lpf + env_amount * env_gain * (20000.0 - self.smoothed_lpf);
        let modulated_hpf = self.smoothed_hpf - env_amount * env_gain * (self.smoothed_hpf - 20.0);

        // Calculate LPF & HPF alphas
        let alpha_lp = (2.0 * std::f32::consts::PI * modulated_lpf / sample_rate).clamp(0.0, 1.0);
        let alpha_hp = (2.0 * std::f32::consts::PI * modulated_hpf / sample_rate).clamp(0.0, 1.0);

        let (val_l, val_r) = if self.granular_mode {
            if self.stretcher.is_none() {
                (0.0, 0.0)
            } else {
                if self.output_read_idx >= self.output_queue[0].len() {
                    self.smoothed_speed += 0.1 * (self.granular_speed - self.smoothed_speed);
                    let speed = self.smoothed_speed.max(0.01);
                    
                    let out_size = 256;
                    let next_playhead = self.playhead + out_size as f64 * speed;
                    let chunk_size = next_playhead.round() as usize - self.playhead.round() as usize;
                    
                    let mut input_chunk = vec![vec![0.0f32; chunk_size]; channels];
                    let loop_len = self.end_frame.saturating_sub(self.start_frame);
                    for i in 0..chunk_size {
                        let mut idx = (self.playhead + i as f64).round() as usize;
                        if loop_enabled && loop_len > 0 {
                            if idx >= self.end_frame {
                                idx = self.start_frame + (idx - self.end_frame) % loop_len;
                            }
                        } else {
                            if idx >= self.end_frame {
                                continue;
                            }
                        }
                        for c in 0..channels {
                            let sample_idx = idx * channels + c;
                            input_chunk[c][i] = if sample_idx < buffer.len() {
                                buffer[sample_idx]
                            } else {
                                0.0
                            };
                        }
                    }
                    
                    self.playhead = next_playhead;
                    if loop_enabled && loop_len > 0 {
                        if self.playhead >= self.end_frame as f64 {
                            let diff = self.playhead - self.end_frame as f64;
                            self.playhead = self.start_frame as f64 + diff.rem_euclid(loop_len as f64);
                        }
                    }
                    
                    // If we've reached the end and loop is disabled, release the envelope
                    if !loop_enabled && self.playhead >= self.end_frame as f64 {
                        self.envelope.release();
                    }
                    
                    let mut output_chunk = vec![vec![0.0f32; out_size]; channels];
                    
                    if let Some(s) = &mut self.stretcher {
                        let semitones = (self.note as f32 - self.root_note as f32) + pitch_bend_semitones - self.sr_correction_semitones;
                        s.set_transpose_semitones(semitones, None);
                        s.process_vec(&input_chunk, chunk_size as i32, &mut output_chunk, out_size as i32);
                    }
                    
                    self.output_queue = output_chunk;
                    self.output_read_idx = 0;
                }
                
                let l = self.output_queue[0][self.output_read_idx];
                let r = if channels == 2 {
                    self.output_queue[1][self.output_read_idx]
                } else {
                    l
                };
                self.output_read_idx += 1;
                
                (l, r)
            }
        } else {
            // Non-granular (Resample) mode
            let p = self.playhead;
            let max_frames = self.end_frame as f64;
            if p >= max_frames {
                (0.0, 0.0)
            } else {
                let end_fade = self.no_loop_end_fade_gain(p, self.step, loop_enabled);
                let l = self.get_sample_looped(p, 0, buffer, channels, loop_enabled) * end_fade;
                let r = if channels == 2 {
                    self.get_sample_looped(p, 1, buffer, channels, loop_enabled) * end_fade
                } else {
                    l
                };
                (l, r)
            }
        };

        // Apply 4-pole LPF & HPF to Left Channel
        let mut cur_lp_l = val_l;
        for stage in 0..4 {
            self.filter_lp_l[stage] += alpha_lp * (cur_lp_l - self.filter_lp_l[stage]);
            cur_lp_l = self.filter_lp_l[stage];
        }
        let lp_l = cur_lp_l;

        let mut cur_hp_l = lp_l;
        for stage in 0..4 {
            self.filter_hp_lp_l[stage] += alpha_hp * (cur_hp_l - self.filter_hp_lp_l[stage]);
            cur_hp_l = cur_hp_l - self.filter_hp_lp_l[stage];
        }
        let hp_l = cur_hp_l;

        // Apply 4-pole LPF & HPF to Right Channel
        let mut cur_lp_r = val_r;
        for stage in 0..4 {
            self.filter_lp_r[stage] += alpha_lp * (cur_lp_r - self.filter_lp_r[stage]);
            cur_lp_r = self.filter_lp_r[stage];
        }
        let lp_r = cur_lp_r;

        let mut cur_hp_r = lp_r;
        for stage in 0..4 {
            self.filter_hp_lp_r[stage] += alpha_hp * (cur_hp_r - self.filter_hp_lp_r[stage]);
            cur_hp_r = cur_hp_r - self.filter_hp_lp_r[stage];
        }
        let hp_r = cur_hp_r;

        let voice_gain = env_gain * self.velocity * volume;
        let out_l = hp_l * voice_gain;
        let out_r = hp_r * voice_gain;

        // Advance playhead in resample mode
        if !self.granular_mode {
            self.playhead += self.step;
            let max_frames = self.end_frame as f64;
            let start_frame = self.start_frame;
            let end_frame = self.end_frame;
            let loop_len = end_frame.saturating_sub(start_frame);

            if self.playhead >= max_frames {
                if loop_enabled && loop_len > 0 {
                    let fade_len = self.loop_fade_samples.min(loop_len / 4);
                    self.playhead = (start_frame + fade_len) as f64 + (self.playhead - max_frames);
                    if self.playhead >= max_frames || self.playhead < start_frame as f64 {
                        self.playhead = start_frame as f64;
                    }
                } else {
                    self.playhead = max_frames;
                    self.envelope.release();
                }
            }
        }

        Some((out_l, out_r))
    }
}
