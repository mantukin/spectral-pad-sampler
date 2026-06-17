use rodio::Source;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use ssstretch::Stretch;


#[inline(always)]
fn interpolate_hermite(y0: f32, y1: f32, y2: f32, y3: f32, f: f32) -> f32 {
    let c0 = y1;
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * f + c2) * f + c1) * f + c0
}

pub struct SharedBufferSource {
    buffer: Arc<Vec<f32>>,
    reversed_buffer: Arc<Vec<f32>>,
    is_reversed: bool,
    channels: u16,
    sample_rate: u32,
    playhead: f64,
    step: f64,
    current_channel: u16,
    loop_enabled: bool,
    finished: bool,
    start_frame: usize,
    end_frame: usize,
    playhead_tracker: Arc<AtomicU32>,
    loop_fade_samples: usize,
    granular_mode: bool,
    pub stretcher: Option<Stretch>,
    pub output_queue: Vec<Vec<f32>>,
    pub output_read_idx: usize,
    granular_speed: Arc<std::sync::atomic::AtomicU32>,
    smoothed_speed: f64,
    no_loop_release_fade_frames: usize,
    pub reverse: Arc<std::sync::atomic::AtomicBool>,
}

impl Clone for SharedBufferSource {
    fn clone(&self) -> Self {
        let mut playhead = self.playhead;
        let mut output_queue = self.output_queue.clone();
        let mut output_read_idx = self.output_read_idx;

        let active_buffer = if self.is_reversed { &self.reversed_buffer } else { &self.buffer };

        let stretcher = if self.granular_mode {
            let mut s = Stretch::new();
            s.preset_cheaper(self.channels as i32, self.sample_rate as f32);
            let semitones = self.step.log2() as f32 * 12.0;
            s.set_transpose_semitones(semitones, None);
            
            let seek_samples = (s.block_samples() + s.interval_samples()) as usize;
            if seek_samples > 0 {
                let mut pr_input = vec![vec![0.0f32; seek_samples]; self.channels as usize];
                let ch = self.channels as usize;
                let start_idx = self.playhead as usize;
                for i in 0..seek_samples {
                    let frame_idx = if start_idx >= seek_samples {
                        Some(start_idx - seek_samples + i)
                    } else if self.loop_enabled {
                        let loop_len = self.end_frame - self.start_frame;
                        if loop_len > 0 {
                            let offset = seek_samples - i;
                            let wrapped_offset = offset % loop_len;
                            if wrapped_offset == 0 {
                                Some(self.start_frame)
                            } else {
                                Some(self.end_frame - wrapped_offset)
                            }
                        } else {
                            Some(0)
                        }
                    } else {
                        let target_idx = start_idx as isize - seek_samples as isize + i as isize;
                        if target_idx >= 0 {
                            Some(target_idx as usize)
                        } else {
                            None
                        }
                    };
                    for c in 0..ch {
                        let val = if let Some(f_idx) = frame_idx {
                            let idx = f_idx * ch + c;
                            if idx < active_buffer.len() {
                                active_buffer[idx]
                            } else {
                                0.0
                            }
                        } else {
                            0.0
                        };
                        pr_input[c][i] = val;
                    }
                }
                let speed = f32::from_bits(self.granular_speed.load(Ordering::Relaxed)) as f64;
                s.seek_vec(&pr_input, seek_samples as i32, speed);

                // Discard the startup latency
                let input_lat = s.input_latency() as f64;
                let output_lat = s.output_latency() as f64;
                let discard_target = (output_lat + input_lat / speed.max(0.01)) as usize;
                
                let out_size = 256;
                let mut temp_queue = vec![Vec::new(); ch];
                let loop_len = self.end_frame.saturating_sub(self.start_frame);
                
                let mut discard_playhead = self.playhead;
                
                while temp_queue[0].len() < discard_target {
                    let next_playhead = discard_playhead + out_size as f64 * speed.max(0.01);
                    let chunk_size = next_playhead.round() as usize - discard_playhead.round() as usize;
                    
                    let mut input_chunk = vec![vec![0.0f32; chunk_size]; ch];
                    for i in 0..chunk_size {
                        let mut idx = (discard_playhead + i as f64).round() as usize;
                        if self.loop_enabled && loop_len > 0 {
                            if idx >= self.end_frame {
                                idx = self.start_frame + (idx - self.end_frame) % loop_len;
                            }
                        } else {
                            if idx >= self.end_frame {
                                continue;
                            }
                        }
                        for c in 0..ch {
                            let sample_idx = idx * ch + c;
                            input_chunk[c][i] = if sample_idx < active_buffer.len() {
                                active_buffer[sample_idx]
                            } else {
                                0.0
                            };
                        }
                    }
                    discard_playhead = next_playhead;
                    if self.loop_enabled && loop_len > 0 {
                        if discard_playhead >= self.end_frame as f64 {
                            let diff = discard_playhead - self.end_frame as f64;
                            discard_playhead = self.start_frame as f64 + diff.rem_euclid(loop_len as f64);
                        }
                    }
                    
                    let mut output_chunk = vec![vec![0.0f32; out_size]; ch];
                    s.process_vec(&input_chunk, chunk_size as i32, &mut output_chunk, out_size as i32);
                    
                    for c in 0..ch {
                        temp_queue[c].extend_from_slice(&output_chunk[c]);
                    }
                }
                
                output_queue = vec![Vec::new(); ch];
                for c in 0..ch {
                    if temp_queue[c].len() > discard_target {
                        output_queue[c] = temp_queue[c][discard_target..].to_vec();
                    }
                }
                
                playhead = discard_playhead;
                output_read_idx = 0;
            }
            Some(s)
        } else {
            None
        };

        Self {
            buffer: self.buffer.clone(),
            reversed_buffer: self.reversed_buffer.clone(),
            is_reversed: self.is_reversed,
            channels: self.channels,
            sample_rate: self.sample_rate,
            playhead,
            step: self.step,
            current_channel: self.current_channel,
            loop_enabled: self.loop_enabled,
            finished: self.finished,
            start_frame: self.start_frame,
            end_frame: self.end_frame,
            playhead_tracker: self.playhead_tracker.clone(),
            loop_fade_samples: self.loop_fade_samples,
            granular_mode: self.granular_mode,
            stretcher,
            output_queue,
            output_read_idx,
            granular_speed: self.granular_speed.clone(),
            smoothed_speed: self.smoothed_speed,
            no_loop_release_fade_frames: self.no_loop_release_fade_frames,
            reverse: self.reverse.clone(),
        }
    }
}

impl SharedBufferSource {
    pub fn new(
        buffer: Arc<Vec<f32>>,
        reversed_buffer: Arc<Vec<f32>>,
        channels: u16,
        sample_rate: u32,
        pitch_factor: f32,
        loop_enabled: bool,
        start_frame: usize,
        end_frame: usize,
        playhead_tracker: Arc<AtomicU32>,
        granular_mode: bool,
        loop_fade_samples: usize,
        no_loop_release_fade_seconds: f32,
        _granular_buffer_size: usize,
        granular_speed: Arc<AtomicU32>,
        reverse: Arc<std::sync::atomic::AtomicBool>,
    ) -> Self {
        let buf_len = buffer.len();
        let ch = channels as usize;
        let total_frames = if ch > 0 { buf_len / ch } else { 0 };

        let start_frame = start_frame.min(total_frames);
        let end_frame = end_frame.min(total_frames).max(start_frame + 1);

        let initial_speed = f32::from_bits(granular_speed.load(Ordering::Relaxed)) as f64;
        let no_loop_release_fade_frames =
            (no_loop_release_fade_seconds.max(0.0) * sample_rate as f32).round() as usize;

        let is_reversed = reverse.load(Ordering::Relaxed);
        let (start_frame, end_frame) = if is_reversed {
            (total_frames - end_frame, total_frames - start_frame)
        } else {
            (start_frame, end_frame)
        };
        let active_buffer = if is_reversed { &reversed_buffer } else { &buffer };

        let mut stretcher = None;
        let mut output_queue = vec![Vec::new(); ch];
        let mut output_read_idx = 0;

        let mut playhead = start_frame as f64;

        if granular_mode && ch > 0 {
            let mut s = Stretch::new();
            s.preset_cheaper(channels as i32, sample_rate as f32);
            
            // Set transpose
            let semitones = (pitch_factor as f64).log2() as f32 * 12.0;
            s.set_transpose_semitones(semitones, None);

            // Pre-roll warm up using seek_vec
            let seek_samples = (s.block_samples() + s.interval_samples()) as usize;
            if seek_samples > 0 {
                let mut pr_input = vec![vec![0.0f32; seek_samples]; ch];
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
                    for c in 0..ch {
                        let val = if let Some(f_idx) = frame_idx {
                            let idx = f_idx * ch + c;
                            if idx < active_buffer.len() {
                                active_buffer[idx]
                            } else {
                                0.0
                            }
                        } else {
                            0.0
                        };
                        pr_input[c][i] = val;
                    }
                }
                s.seek_vec(&pr_input, seek_samples as i32, initial_speed);
            }

            // Discard the startup latency
            let input_lat = s.input_latency() as f64;
            let output_lat = s.output_latency() as f64;
            let discard_target = (output_lat + input_lat / initial_speed.max(0.01)) as usize;
            
            let out_size = 256;
            let mut temp_queue = vec![Vec::new(); ch];
            let loop_len = end_frame.saturating_sub(start_frame);
            
            while temp_queue[0].len() < discard_target {
                let next_playhead = playhead + out_size as f64 * initial_speed.max(0.01);
                let chunk_size = next_playhead.round() as usize - playhead.round() as usize;
                
                let mut input_chunk = vec![vec![0.0f32; chunk_size]; ch];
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
                    for c in 0..ch {
                        let sample_idx = idx * ch + c;
                        input_chunk[c][i] = if sample_idx < active_buffer.len() {
                            active_buffer[sample_idx]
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
                
                let mut output_chunk = vec![vec![0.0f32; out_size]; ch];
                s.process_vec(&input_chunk, chunk_size as i32, &mut output_chunk, out_size as i32);
                
                for c in 0..ch {
                    temp_queue[c].extend_from_slice(&output_chunk[c]);
                }
            }
            
            for c in 0..ch {
                if temp_queue[c].len() > discard_target {
                    output_queue[c] = temp_queue[c][discard_target..].to_vec();
                }
            }
            
            stretcher = Some(s);
            output_read_idx = 0;
        }

        Self {
            buffer,
            reversed_buffer,
            is_reversed,
            channels,
            sample_rate,
            playhead,
            step: pitch_factor as f64,
            current_channel: 0,
            loop_enabled,
            finished: false,
            start_frame,
            end_frame,
            playhead_tracker,
            loop_fade_samples,
            granular_mode,
            stretcher,
            output_queue,
            output_read_idx,
            granular_speed,
            smoothed_speed: initial_speed,
            no_loop_release_fade_frames,
            reverse,
        }
    }

    #[inline(always)]
    fn get_sample_at(&self, p: f64, c: usize) -> f32 {
        let active_buf = if self.is_reversed { &self.reversed_buffer } else { &self.buffer };
        let buf_len = active_buf.len();
        if buf_len == 0 {
            return 0.0;
        }
        let ch = self.channels as usize;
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
            } else if self.loop_enabled {
                end_frame.saturating_sub(1)
            } else {
                start_frame
            };
            let frame1 = idx;
            let frame2 = if idx + 1 < end_frame {
                idx + 1
            } else if self.loop_enabled {
                start_frame
            } else {
                idx
            };
            let frame3 = if idx + 2 < end_frame {
                idx + 2
            } else if self.loop_enabled {
                start_frame + (idx + 2 - end_frame) % loop_len
            } else {
                end_frame.saturating_sub(1)
            };

            let y0 = active_buf[frame0 * 2 + c];
            let y1 = active_buf[frame1 * 2 + c];
            let y2 = active_buf[frame2 * 2 + c];
            let y3 = active_buf[frame3 * 2 + c];

            interpolate_hermite(y0, y1, y2, y3, f)
        } else {
            let frame0 = if idx > start_frame {
                idx - 1
            } else if self.loop_enabled {
                end_frame.saturating_sub(1)
            } else {
                start_frame
            };
            let frame1 = idx;
            let frame2 = if idx + 1 < end_frame {
                idx + 1
            } else if self.loop_enabled {
                start_frame
            } else {
                idx
            };
            let frame3 = if idx + 2 < end_frame {
                idx + 2
            } else if self.loop_enabled {
                start_frame + (idx + 2 - end_frame) % loop_len
            } else {
                end_frame.saturating_sub(1)
            };

            let y0 = active_buf[frame0];
            let y1 = active_buf[frame1];
            let y2 = active_buf[frame2];
            let y3 = active_buf[frame3];

            interpolate_hermite(y0, y1, y2, y3, f)
        }
    }

    fn get_sample_looped(&self, p: f64, c: usize) -> f32 {
        let start_frame = self.start_frame;
        let end_frame = self.end_frame;
        let loop_len = end_frame.saturating_sub(start_frame);

        if loop_len == 0 || self.buffer.is_empty() {
            return 0.0;
        }

        let mut p = p;
        if self.loop_enabled {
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

                let val_out = self.get_sample_at(p, c);
                let val_in = self.get_sample_at(p_start, c);
                return val_out * g_out as f32 + val_in * g_in as f32;
            }
        } else {
            p = p.clamp(start_frame as f64, (end_frame - 1) as f64);
        }

        self.get_sample_at(p, c)
    }

    fn no_loop_end_fade_gain(&self, p: f64, advance_per_frame: f64) -> f32 {
        if self.loop_enabled || self.no_loop_release_fade_frames == 0 {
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


}

impl Iterator for SharedBufferSource {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        if self.finished || self.buffer.is_empty() {
            return None;
        }

        // Handle real-time reverse state changes
        let target_reverse = self.reverse.load(Ordering::Relaxed);
        if self.is_reversed != target_reverse {
            self.is_reversed = target_reverse;
            let total_frames = self.buffer.len() / self.channels as usize;
            if total_frames > 0 {
                let old_start = self.start_frame;
                let old_end = self.end_frame;
                self.start_frame = total_frames - old_end;
                self.end_frame = total_frames - old_start;
                self.playhead = (total_frames as f64 - self.playhead).clamp(0.0, total_frames as f64);
            }
        }

        let start_frame = self.start_frame;
        let end_frame = self.end_frame;
        let loop_len = end_frame.saturating_sub(start_frame);
        let total_frames = self.buffer.len() / self.channels as usize;

        if loop_len == 0 {
            self.finished = true;
            self.playhead_tracker.store(u32::MAX, Ordering::Relaxed);
            return None;
        }

        let active_buf = if self.is_reversed { &self.reversed_buffer } else { &self.buffer };

        let sample = if self.granular_mode {
            let c = self.current_channel as usize;
            
            if self.stretcher.is_none() {
                return None;
            }

            if self.output_read_idx >= self.output_queue[0].len() {
                let target_speed = f32::from_bits(self.granular_speed.load(Ordering::Relaxed)) as f64;
                self.smoothed_speed += 0.002 * (target_speed - self.smoothed_speed);
                let speed = self.smoothed_speed.max(0.01);

                let out_size = 256;
                let next_playhead = self.playhead + out_size as f64 * speed;
                let chunk_size = next_playhead.round() as usize - self.playhead.round() as usize;

                let channels = self.channels as usize;
                let mut input_chunk = vec![vec![0.0f32; chunk_size]; channels];
                let loop_len = self.end_frame.saturating_sub(self.start_frame);
                for i in 0..chunk_size {
                    let mut idx = (self.playhead + i as f64).round() as usize;
                    if self.loop_enabled && loop_len > 0 {
                        if idx >= self.end_frame {
                            idx = self.start_frame + (idx - self.end_frame) % loop_len;
                        }
                    } else {
                        if idx >= self.end_frame {
                            continue;
                        }
                    }
                    for c_idx in 0..channels {
                        let sample_idx = idx * channels + c_idx;
                        input_chunk[c_idx][i] = if sample_idx < active_buf.len() {
                            active_buf[sample_idx]
                        } else {
                            0.0
                        };
                    }
                }

                self.playhead = next_playhead;
                if self.loop_enabled && loop_len > 0 {
                    if self.playhead >= self.end_frame as f64 {
                        let diff = self.playhead - self.end_frame as f64;
                        self.playhead = self.start_frame as f64 + diff.rem_euclid(loop_len as f64);
                    }
                }

                let tracker_pos = if self.is_reversed {
                    (total_frames as f64 - self.playhead).floor() as u32
                } else {
                    self.playhead.floor() as u32
                };
                self.playhead_tracker.store(tracker_pos, Ordering::Relaxed);

                if !self.loop_enabled && self.playhead >= self.end_frame as f64 {
                    self.finished = true;
                    self.playhead_tracker.store(u32::MAX, Ordering::Relaxed);
                }

                let mut output_chunk = vec![vec![0.0f32; out_size]; channels];
                if let Some(s) = &mut self.stretcher {
                    s.process_vec(&input_chunk, chunk_size as i32, &mut output_chunk, out_size as i32);
                }

                self.output_queue = output_chunk;
                self.output_read_idx = 0;
            }

            let mut output_sample = self.output_queue[c][self.output_read_idx];
            output_sample *= self.no_loop_end_fade_gain(self.playhead, self.smoothed_speed);

            self.current_channel += 1;
            if self.current_channel >= self.channels {
                self.current_channel = 0;
                self.output_read_idx += 1;
            }

            output_sample
        } else {
            let p = self.playhead;

            let max_frames = end_frame as f64;
            if p >= max_frames {
                self.finished = true;
                self.playhead_tracker.store(u32::MAX, Ordering::Relaxed);
                return None;
            }

            let c = self.current_channel as usize;
            let val = self.get_sample_looped(p, c) * self.no_loop_end_fade_gain(p, self.step);

            self.current_channel += 1;
            if self.current_channel >= self.channels {
                self.current_channel = 0;

                let tracker_pos = if self.is_reversed {
                    (total_frames as f64 - self.playhead).floor() as u32
                } else {
                    self.playhead.floor() as u32
                };
                self.playhead_tracker
                    .store(tracker_pos, Ordering::Relaxed);

                self.playhead += self.step;

                if self.playhead >= max_frames {
                    if self.loop_enabled {
                        let fade_len = self.loop_fade_samples.min(loop_len / 4);
                        self.playhead = (start_frame + fade_len) as f64 + (self.playhead - max_frames);
                        if self.playhead >= max_frames || self.playhead < start_frame as f64 {
                            self.playhead = start_frame as f64;
                        }
                    } else {
                        self.finished = true;
                        self.playhead_tracker.store(u32::MAX, Ordering::Relaxed);
                    }
                }
            }
            val
        };

        Some(sample)
    }
}

impl Source for SharedBufferSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn total_duration(&self) -> Option<std::time::Duration> {
        if self.loop_enabled {
            None
        } else {
            let num_samples = (self.end_frame - self.start_frame) as f32;
            let seconds = num_samples / self.sample_rate as f32;
            Some(std::time::Duration::from_secs_f32(seconds))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum AdsrState {
    Attack,
    Decay,
    Sustain,
    Release,
    Finished,
}

pub struct AdsrSource<I> {
    input: I,
    released: Arc<AtomicBool>,

    // Envelope settings
    attack_samples: usize,
    decay_samples: usize,
    sustain_level: f32,
    release_sec: f32,

    // Status
    sample_rate: u32,
    channels: u16,

    current_channel: u16,
    current_frame: usize,

    state: AdsrState,
    decay_offset: usize,
    release_start_frame: usize,
    release_start_gain: f32,
    current_gain: f32,

    // Filter settings
    lpf_cutoff: Arc<AtomicU32>,
    hpf_cutoff: Arc<AtomicU32>,
    filter_env: Arc<AtomicU32>,

    // Filter state (4-pole LP and HP cascades)
    filter_lp_l: [f32; 4],
    filter_lp_r: [f32; 4],
    filter_hp_lp_l: [f32; 4],
    filter_hp_lp_r: [f32; 4],

    // Parameter smoothing state
    smoothed_lpf: f32,
    smoothed_hpf: f32,

    // Real-time Mono summing
    mono_enabled: Arc<AtomicBool>,
    mono_temp_right: f32,
}

impl<I> AdsrSource<I>
where
    I: Source<Item = f32>,
{
    pub fn new(
        input: I,
        released: Arc<AtomicBool>,
        attack_sec: f32,
        decay_sec: f32,
        sustain_level: f32,
        release_sec: f32,
        lpf_cutoff: Arc<AtomicU32>,
        hpf_cutoff: Arc<AtomicU32>,
        filter_env: Arc<AtomicU32>,
        mono_enabled: Arc<AtomicBool>,
    ) -> Self {
        let sample_rate = input.sample_rate();
        let channels = input.channels();
        let attack_samples = (attack_sec * sample_rate as f32) as usize;
        let decay_samples = (decay_sec * sample_rate as f32) as usize;

        let initial_lpf = f32::from_bits(lpf_cutoff.load(Ordering::Relaxed));
        let initial_hpf = f32::from_bits(hpf_cutoff.load(Ordering::Relaxed));

        Self {
            input,
            released,
            attack_samples,
            decay_samples,
            sustain_level,
            release_sec,
            sample_rate,
            channels,
            current_channel: 0,
            current_frame: 0,
            state: AdsrState::Attack,
            decay_offset: 0,
            release_start_frame: 0,
            release_start_gain: 0.0,
            current_gain: 0.0,
            lpf_cutoff,
            hpf_cutoff,
            filter_env,
            filter_lp_l: [0.0; 4],
            filter_lp_r: [0.0; 4],
            filter_hp_lp_l: [0.0; 4],
            filter_hp_lp_r: [0.0; 4],
            smoothed_lpf: initial_lpf,
            smoothed_hpf: initial_hpf,
            mono_enabled,
            mono_temp_right: 0.0,
        }
    }
}

impl<I> Iterator for AdsrSource<I>
where
    I: Source<Item = f32>,
{
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        if self.state == AdsrState::Finished {
            return None;
        }

        // Check if released flag was toggled externally
        if self.state != AdsrState::Release && self.released.load(Ordering::SeqCst) {
            self.state = AdsrState::Release;
            self.release_start_frame = self.current_frame;
            self.release_start_gain = self.current_gain;
        }

        // Update envelope gain on the first channel of each frame
        if self.current_channel == 0 {
            let n = self.current_frame;
            match self.state {
                AdsrState::Attack => {
                    if self.attack_samples == 0 {
                        self.state = AdsrState::Decay;
                        self.decay_offset = n;
                        let decay_n = n - self.decay_offset;
                        if self.decay_samples == 0 || decay_n >= self.decay_samples {
                            self.state = AdsrState::Sustain;
                            self.current_gain = self.sustain_level;
                        } else {
                            let t = decay_n as f32 / self.decay_samples as f32;
                            self.current_gain = 1.0 - (1.0 - self.sustain_level) * t;
                        }
                    } else if n >= self.attack_samples {
                        self.state = AdsrState::Decay;
                        self.decay_offset = n;
                        self.current_gain = 1.0;
                    } else {
                        self.current_gain = n as f32 / self.attack_samples as f32;
                    }
                }
                AdsrState::Decay => {
                    let decay_n = n - self.decay_offset;
                    if self.decay_samples == 0 || decay_n >= self.decay_samples {
                        self.state = AdsrState::Sustain;
                        self.current_gain = self.sustain_level;
                    } else {
                        let t = decay_n as f32 / self.decay_samples as f32;
                        self.current_gain = 1.0 - (1.0 - self.sustain_level) * t;
                    }
                }
                AdsrState::Sustain => {
                    self.current_gain = self.sustain_level;
                }
                AdsrState::Release => {
                    let release_n = n - self.release_start_frame;
                    let time_sec = release_n as f32 / self.sample_rate as f32;
                    if self.release_sec <= 0.005 || time_sec >= self.release_sec {
                        self.state = AdsrState::Finished;
                        self.current_gain = 0.0;
                    } else {
                        // Smooth exponential decay (tau = release / 4.0)
                        let tau = (self.release_sec / 4.0).max(0.001);
                        self.current_gain = self.release_start_gain * (-time_sec / tau).exp();
                    }
                }
                AdsrState::Finished => {
                    self.current_gain = 0.0;
                }
            }
        }

        let sample = if self.channels == 2 && self.mono_enabled.load(Ordering::Relaxed) {
            if self.current_channel == 0 {
                match self.input.next() {
                    Some(s) => s,
                    None => {
                        if self.state != AdsrState::Release && self.state != AdsrState::Finished {
                            self.state = AdsrState::Release;
                            self.release_start_frame = self.current_frame;
                            self.release_start_gain = self.current_gain;
                        }
                        0.0
                    }
                }
            } else {
                0.0
            }
        } else {
            match self.input.next() {
                Some(s) => s,
                None => {
                    // Trigger release if input ends prematurely
                    if self.state != AdsrState::Release && self.state != AdsrState::Finished {
                        self.state = AdsrState::Release;
                        self.release_start_frame = self.current_frame;
                        self.release_start_gain = self.current_gain;
                    }
                    0.0
                }
            }
        };

        // Parameter smoothing (10ms time constant)
        let target_lpf = f32::from_bits(self.lpf_cutoff.load(Ordering::Relaxed));
        let target_hpf = f32::from_bits(self.hpf_cutoff.load(Ordering::Relaxed));
        let env_amount = f32::from_bits(self.filter_env.load(Ordering::Relaxed));

        let smooth_coeff = 0.005f32;
        self.smoothed_lpf += smooth_coeff * (target_lpf - self.smoothed_lpf);
        self.smoothed_hpf += smooth_coeff * (target_hpf - self.smoothed_hpf);

        // Apply Envelope Modulation to LPF & HPF Cutoffs (Additive / Opening)
        let modulated_lpf = self.smoothed_lpf + env_amount * self.current_gain * (20000.0 - self.smoothed_lpf);
        let modulated_hpf = self.smoothed_hpf - env_amount * self.current_gain * (self.smoothed_hpf - 20.0);

        // Calculate LPF & HPF alphas
        let alpha_lp =
            (2.0 * std::f32::consts::PI * modulated_lpf / self.sample_rate as f32).clamp(0.0, 1.0);
        let alpha_hp = (2.0 * std::f32::consts::PI * modulated_hpf / self.sample_rate as f32)
            .clamp(0.0, 1.0);

        // Apply 4-pole LPF & HPF to Left/Right/Mono Channels
        let filtered = if self.channels == 2 {
            if self.current_channel == 0 {
                // Left channel LPF
                let mut cur_lp_l = sample;
                for stage in 0..4 {
                    self.filter_lp_l[stage] += alpha_lp * (cur_lp_l - self.filter_lp_l[stage]);
                    cur_lp_l = self.filter_lp_l[stage];
                }
                let lp = cur_lp_l;
                // Left channel HPF
                let mut cur_hp_l = lp;
                for stage in 0..4 {
                    self.filter_hp_lp_l[stage] += alpha_hp * (cur_hp_l - self.filter_hp_lp_l[stage]);
                    cur_hp_l = cur_hp_l - self.filter_hp_lp_l[stage];
                }
                
                if self.mono_enabled.load(Ordering::Relaxed) {
                    let r_sample = match self.input.next() {
                        Some(s) => s,
                        None => {
                            if self.state != AdsrState::Release && self.state != AdsrState::Finished {
                                self.state = AdsrState::Release;
                                self.release_start_frame = self.current_frame;
                                self.release_start_gain = self.current_gain;
                            }
                            0.0
                        }
                    };
                    // Right channel LPF
                    let mut cur_lp_r = r_sample;
                    for stage in 0..4 {
                        self.filter_lp_r[stage] += alpha_lp * (cur_lp_r - self.filter_lp_r[stage]);
                        cur_lp_r = self.filter_lp_r[stage];
                    }
                    let lp_r = cur_lp_r;
                    // Right channel HPF
                    let mut cur_hp_r = lp_r;
                    for stage in 0..4 {
                        self.filter_hp_lp_r[stage] += alpha_hp * (cur_hp_r - self.filter_hp_lp_r[stage]);
                        cur_hp_r = cur_hp_r - self.filter_hp_lp_r[stage];
                    }
                    
                    let mono_val = (cur_hp_l + cur_hp_r) * 0.5;
                    self.mono_temp_right = mono_val;
                    mono_val
                } else {
                    cur_hp_l
                }
            } else {
                if self.mono_enabled.load(Ordering::Relaxed) {
                    self.mono_temp_right
                } else {
                    // Right channel LPF
                    let mut cur_lp_r = sample;
                    for stage in 0..4 {
                        self.filter_lp_r[stage] += alpha_lp * (cur_lp_r - self.filter_lp_r[stage]);
                        cur_lp_r = self.filter_lp_r[stage];
                    }
                    let lp = cur_lp_r;
                    // Right channel HPF
                    let mut cur_hp_r = lp;
                    for stage in 0..4 {
                        self.filter_hp_lp_r[stage] += alpha_hp * (cur_hp_r - self.filter_hp_lp_r[stage]);
                        cur_hp_r = cur_hp_r - self.filter_hp_lp_r[stage];
                    }
                    cur_hp_r
                }
            }
        } else {
            // Mono channel LPF & HPF
            let mut cur_lp_l = sample;
            for stage in 0..4 {
                self.filter_lp_l[stage] += alpha_lp * (cur_lp_l - self.filter_lp_l[stage]);
                cur_lp_l = self.filter_lp_l[stage];
            }
            let lp = cur_lp_l;
            // Mono channel HPF
            let mut cur_hp_l = lp;
            for stage in 0..4 {
                self.filter_hp_lp_l[stage] += alpha_hp * (cur_hp_l - self.filter_hp_lp_l[stage]);
                cur_hp_l = cur_hp_l - self.filter_hp_lp_l[stage];
            }
            cur_hp_l
        };

        let output_sample = filtered * self.current_gain;

        self.current_channel += 1;
        if self.current_channel >= self.channels {
            self.current_channel = 0;
            self.current_frame += 1;
        }

        if self.state == AdsrState::Finished {
            None
        } else {
            Some(output_sample)
        }
    }
}

impl<I> Source for AdsrSource<I>
where
    I: Source<Item = f32>,
{
    fn current_frame_len(&self) -> Option<usize> {
        self.input.current_frame_len()
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn total_duration(&self) -> Option<std::time::Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DummySource {
        val: f32,
        channels: u16,
        sample_rate: u32,
    }

    impl Iterator for DummySource {
        type Item = f32;
        fn next(&mut self) -> Option<Self::Item> {
            Some(self.val)
        }
    }

    impl Source for DummySource {
        fn current_frame_len(&self) -> Option<usize> {
            None
        }
        fn channels(&self) -> u16 {
            self.channels
        }
        fn sample_rate(&self) -> u32 {
            self.sample_rate
        }
        fn total_duration(&self) -> Option<std::time::Duration> {
            None
        }
    }

    #[test]
    fn test_shared_buffer_source_loop() {
        let buffer = Arc::new(vec![1.0, 2.0, 3.0]);
        let playhead_tracker = Arc::new(AtomicU32::new(0));
        let mut source = SharedBufferSource::new(
            buffer.clone(),
            buffer.clone(),
            1,
            44100,
            1.0,
            true,
            0,
            buffer.len(),
            playhead_tracker,
            false,
            2048,
            0.0,
            2048,
            Arc::new(AtomicU32::new(1.0f32.to_bits())),
            Arc::new(AtomicBool::new(false)),
        );
        assert_eq!(source.next(), Some(1.0));
        assert_eq!(source.next(), Some(2.0));
        assert_eq!(source.next(), Some(3.0));
        assert_eq!(source.next(), Some(1.0)); // Loops back
    }

    #[test]
    fn test_shared_buffer_source_no_loop() {
        let buffer = Arc::new(vec![1.0, 2.0]);
        let playhead_tracker = Arc::new(AtomicU32::new(0));
        let mut source = SharedBufferSource::new(
            buffer.clone(),
            buffer.clone(),
            1,
            44100,
            1.0,
            false,
            0,
            buffer.len(),
            playhead_tracker,
            false,
            2048,
            0.0,
            2048,
            Arc::new(AtomicU32::new(1.0f32.to_bits())),
            Arc::new(AtomicBool::new(false)),
        );
        assert_eq!(source.next(), Some(1.0));
        assert_eq!(source.next(), Some(2.0));
        assert_eq!(source.next(), None);
    }

    #[test]
    fn test_shared_buffer_source_no_loop_end_fade() {
        let buffer = Arc::new(vec![1.0; 1000]);
        let playhead_tracker = Arc::new(AtomicU32::new(0));
        let mut source = SharedBufferSource::new(
            buffer.clone(),
            buffer.clone(),
            1,
            1000,
            1.0,
            false,
            0,
            buffer.len(),
            playhead_tracker,
            false,
            400,
            0.25,
            2048,
            Arc::new(AtomicU32::new(1.0f32.to_bits())),
            Arc::new(AtomicBool::new(false)),
        );

        for _ in 0..751 {
            assert_eq!(source.next(), Some(1.0));
        }

        let first_fade = source.next().unwrap();
        assert!(first_fade < 1.0);

        let mut last_sample = first_fade;
        for _ in 752..1000 {
            let s = source.next().unwrap();
            assert!(s <= last_sample + 1e-6);
            last_sample = s;
        }

        assert_eq!(source.next(), None);
    }

    #[test]
    fn test_shared_buffer_source_granular() {
        let buffer = Arc::new(vec![1.0; 4096]);
        let playhead_tracker = Arc::new(AtomicU32::new(0));
        let mut source = SharedBufferSource::new(
            buffer.clone(),
            buffer.clone(),
            1,
            44100,
            1.0,
            true,
            0,
            buffer.len(),
            playhead_tracker,
            true,
            2048,
            0.0,
            2048,
            Arc::new(AtomicU32::new(1.0f32.to_bits())),
            Arc::new(AtomicBool::new(false)),
        );
        let sample = source.next();
        assert!(sample.is_some());
    }

    #[test]
    fn test_shared_buffer_source_range() {
        let buffer = Arc::new(vec![1.0, 2.0, 3.0, 4.0, 5.0]);
        let playhead_tracker = Arc::new(AtomicU32::new(0));
        let mut source = SharedBufferSource::new(
            buffer.clone(),
            buffer.clone(),
            1,
            44100,
            1.0,
            true,
            1, // starts at index 1 (value 2.0)
            4, // ends before index 4 (values 2.0, 3.0, 4.0)
            playhead_tracker.clone(),
            false,
            2048,
            0.0,
            2048,
            Arc::new(AtomicU32::new(1.0f32.to_bits())),
            Arc::new(AtomicBool::new(false)),
        );
        assert_eq!(source.next(), Some(2.0));
        assert_eq!(source.next(), Some(3.0));
        assert_eq!(source.next(), Some(4.0));
        assert_eq!(source.next(), Some(2.0)); // Loops back to index 1 (value 2.0)
        assert_eq!(playhead_tracker.load(Ordering::Relaxed), 1); // tracker should store last advanced frame index (index 1)
    }

    #[test]
    fn test_adsr_envelope() {
        let dummy = DummySource {
            val: 1.0,
            channels: 1,
            sample_rate: 1000,
        };
        let released = Arc::new(AtomicBool::new(false));
        let lpf_cutoff = Arc::new(AtomicU32::new(20000.0f32.to_bits()));
        let hpf_cutoff = Arc::new(AtomicU32::new(0.0f32.to_bits()));
        let filter_env = Arc::new(AtomicU32::new(0.0f32.to_bits()));
        // ADSR: attack=0.1s (100 samples), decay=0.1s (100 samples), sustain=0.5, release=0.1s
        let mut adsr = AdsrSource::new(
            dummy,
            released.clone(),
            0.1,
            0.1,
            0.5,
            0.1,
            lpf_cutoff,
            hpf_cutoff,
            filter_env,
            Arc::new(AtomicBool::new(false)),
        );

        // Start: gain should start at 0.0
        assert_eq!(adsr.next(), Some(0.0));

        // Advance 50 samples (middle of attack)
        for _ in 0..49 {
            adsr.next();
        }
        let mid_attack = adsr.next().unwrap();
        assert!((mid_attack - 0.5).abs() < 0.02);

        // Advance to peak of attack
        for _ in 0..49 {
            adsr.next();
        }
        let peak_attack = adsr.next().unwrap();
        assert!((peak_attack - 1.0).abs() < 0.02);

        // Advance to mid decay
        for _ in 0..50 {
            adsr.next();
        }
        let mid_decay = adsr.next().unwrap();
        // mid point between 1.0 and 0.5 is 0.75
        assert!((mid_decay - 0.75).abs() < 0.02);

        // Advance to sustain
        for _ in 0..100 {
            adsr.next();
        }
        let sustain = adsr.next().unwrap();
        assert!((sustain - 0.5).abs() < 0.02);

        // Release note
        released.store(true, Ordering::SeqCst);

        // Next sample will transition to release
        let release_start = adsr.next().unwrap();
        assert!(release_start <= 0.5);

        // Let it finish
        for _ in 0..150 {
            adsr.next();
        }
        assert_eq!(adsr.next(), None);
    }

    struct StereoDummySource {
        samples: Vec<f32>,
        idx: usize,
    }
    impl Iterator for StereoDummySource {
        type Item = f32;
        fn next(&mut self) -> Option<Self::Item> {
            if self.idx < self.samples.len() {
                let s = self.samples[self.idx];
                self.idx += 1;
                Some(s)
            } else {
                None
            }
        }
    }
    impl Source for StereoDummySource {
        fn current_frame_len(&self) -> Option<usize> { None }
        fn channels(&self) -> u16 { 2 }
        fn sample_rate(&self) -> u32 { 1000 }
        fn total_duration(&self) -> Option<std::time::Duration> { None }
    }

    #[test]
    fn test_adsr_stereo_mono_summing() {
        let dummy = StereoDummySource {
            samples: vec![
                1.0, 3.0, // Frame 0: L=1.0, R=3.0
                2.0, 4.0, // Frame 1: L=2.0, R=4.0
                5.0, 7.0, // Frame 2: L=5.0, R=7.0
            ],
            idx: 0,
        };
        let released = Arc::new(AtomicBool::new(false));
        let lpf_cutoff = Arc::new(AtomicU32::new(20000.0f32.to_bits()));
        let hpf_cutoff = Arc::new(AtomicU32::new(0.0f32.to_bits()));
        let filter_env = Arc::new(AtomicU32::new(0.0f32.to_bits()));
        let mono_enabled = Arc::new(AtomicBool::new(true));

        let mut adsr = AdsrSource::new(
            dummy,
            released,
            0.0, // 0s attack
            0.0, // 0s decay
            1.0, // 1.0 sustain
            1.0, // 1s release
            lpf_cutoff,
            hpf_cutoff,
            filter_env,
            mono_enabled,
        );

        // Frame 0: (1.0 + 3.0)/2 = 2.0.
        let l0 = adsr.next().unwrap();
        let r0 = adsr.next().unwrap();
        assert!((l0 - 2.0).abs() < 1e-4);
        assert!((r0 - 2.0).abs() < 1e-4);

        // Frame 1: (2.0 + 4.0)/2 = 3.0.
        let l1 = adsr.next().unwrap();
        let r1 = adsr.next().unwrap();
        assert!((l1 - 3.0).abs() < 1e-4);
        assert!((r1 - 3.0).abs() < 1e-4);

        // Frame 2: (5.0 + 7.0)/2 = 6.0.
        let l2 = adsr.next().unwrap();
        let r2 = adsr.next().unwrap();
        assert!((l2 - 6.0).abs() < 1e-4);
        assert!((r2 - 6.0).abs() < 1e-4);
    }
}
