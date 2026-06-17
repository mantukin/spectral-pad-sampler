const { invoke } = window.__TAURI__.core;

export class Sampler {
  constructor() {
    this.activeVoices = new Set(); // Keep track of active notes for UI voice count
    this.volume = 0.8;
  }
  
  setBuffer(buffer) {
    // In Rust native version, buffer is loaded to the backend automatically.
    // Kept as a no-op for backward compatibility.
  }
  
  async setADSR() {
    const getVal = (id, def) => {
      const el = document.getElementById(id);
      if (!el) return def;
      const attr = el.getAttribute('data-value');
      const val = parseFloat(attr);
      return isNaN(val) ? def : val;
    };
    
    const attack = getVal('knob-attack', 0.2);
    const decay = getVal('knob-decay', 1.0);
    const sustain = getVal('knob-sustain', 0.8);
    const release = getVal('knob-release', 2.0);
    
    try {
      await invoke('update_sampler_adsr', { attack, decay, sustain, release });
    } catch (e) {
      console.error("Failed to update ADSR in backend sampler:", e);
    }
  }
  
  async setRootNote(note) {
    try {
      await invoke('update_sampler_root_note', { rootNote: note });
    } catch (e) {
      console.error("Failed to set root note in backend sampler:", e);
    }
  }
  
  async setLoop(loop) {
    try {
      await invoke('update_sampler_loop', { loopEnabled: loop });
    } catch (e) {
      console.error("Failed to set loop in backend sampler:", e);
    }
  }
  
  async setGranularMode(enabled) {
    try {
      await invoke('update_sampler_granular_mode', { enabled });
    } catch (e) {
      console.error("Failed to set granular mode in backend sampler:", e);
    }
  }
  
  async setGranularBufferSize(size) {
    try {
      await invoke('update_sampler_granular_buffer_size', { size });
    } catch (e) {
      console.error("Failed to set granular buffer size in backend sampler:", e);
    }
  }

  async setGranularSpeed(speed) {
    try {
      await invoke('update_sampler_granular_speed', { speed });
    } catch (e) {
      console.error("Failed to set granular speed in backend sampler:", e);
    }
  }

  async setLoopFade(fadeMs) {
    try {
      await invoke('update_sampler_loop_fade', { fadeMs });
    } catch (e) {
      console.error("Failed to set loop fade in backend sampler:", e);
    }
  }
  
  async setVolume(vol) {
    this.volume = vol;
    try {
      await invoke('update_sampler_volume', { volume: vol });
    } catch (e) {
      console.error("Failed to set volume in backend sampler:", e);
    }
  }
  
  async setLpfCutoff(lpfCutoff) {
    try {
      await invoke('update_sampler_lpf_cutoff', { lpfCutoff });
    } catch (e) {
      console.error("Failed to set lpf cutoff in backend sampler:", e);
    }
  }
  
  async setHpfCutoff(hpfCutoff) {
    try {
      await invoke('update_sampler_hpf_cutoff', { hpfCutoff });
    } catch (e) {
      console.error("Failed to set hpf cutoff in backend sampler:", e);
    }
  }
  
  async setFilterEnv(filterEnv) {
    try {
      await invoke('update_sampler_filter_env', { filterEnv });
    } catch (e) {
      console.error("Failed to set filter env in backend sampler:", e);
    }
  }
  
  async playNote(note) {
    if (this.activeVoices.has(note)) {
      return;
    }
    this.activeVoices.add(note);
    try {
      await invoke('play_note', { note });
    } catch (e) {
      console.error("Failed to play note in backend sampler:", e);
    }
  }
  
  async stopNote(note) {
    this.activeVoices.delete(note);
    try {
      await invoke('stop_note', { note });
    } catch (e) {
      console.error("Failed to stop note in backend sampler:", e);
    }
  }
  
  async stopAll() {
    this.activeVoices.clear();
    try {
      await invoke('release_all_notes');
    } catch (e) {
      console.error("Failed to release all notes in backend sampler:", e);
    }
  }

  async updateRange(startPercent, endPercent) {
    try {
      await invoke('update_sampler_range', { startPercent, endPercent });
    } catch (e) {
      console.error("Failed to update range in backend sampler:", e);
    }
  }

  async getPlayheads() {
    try {
      return await invoke('get_sampler_playheads');
    } catch (e) {
      console.error("Failed to get playheads from backend sampler:", e);
      return {};
    }
  }

  async loadRawAudioFile(inputPath, maxSeconds = null) {
    try {
      return await invoke('load_raw_audio_file', { inputPath, maxSeconds });
    } catch (e) {
      console.error("Failed to load raw audio file in backend sampler:", e);
      throw e;
    }
  }

  async setReverse(reverse) {
    try {
      await invoke('update_sampler_reverse', { reverse });
    } catch (e) {
      console.error("Failed to set reverse in backend sampler:", e);
    }
  }

  async setMono(mono) {
    try {
      await invoke('update_sampler_mono', { mono });
    } catch (e) {
      console.error("Failed to set mono in backend sampler:", e);
    }
  }
}

