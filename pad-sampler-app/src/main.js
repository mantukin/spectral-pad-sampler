import { Sampler } from './sampler.js';

// Global State
let sampler = new Sampler();
let selectedFilePath = "";
let generatedTempPath = "";
let generatedSamples = null;
let generatedSampleRate = 44100;
let mode = "mean";
let contrastEnabled = true;
let octave = 4; // Base octave (C4 = MIDI 60)
let keysPressed = new Map(); // computerKey -> midiNote
let startPercent = 0.0;
let endPercent = 1.0;
let viewStart = 0.0;
let viewEnd = 1.0;
let waveformVerticalScale = 1.0;
let detectedBpm = 120.0;
let gridSnapEnabled = false;
let gridDivision = 1;
let reverseEnabled = false;
let monoEnabled = false;
let gridOffset = 0.0;

// Exponential speed slider mapping (0.10x to 3.00x)
function mapSliderToSpeed(sliderVal) {
  const x = parseFloat(sliderVal ?? 68) / 100.0;
  const speed = 0.10 * Math.pow(30.0, x);
  return Math.round(speed / 0.05) * 0.05;
}

// Check if Tauri is present
const isTauri = typeof window !== 'undefined' && window.__TAURI__ !== undefined;

class Knob {
  constructor(element, onChange) {
    this.element = element;
    this.onChange = onChange;
    
    this.min = parseFloat(element.dataset.min ?? 0);
    this.max = parseFloat(element.dataset.max ?? 100);
    this.step = parseFloat(element.dataset.step ?? 1);
    this.value = parseFloat(element.dataset.value ?? this.min);
    this.defaultValue = this.value;
    
    // Support custom knob-face sprite WebP rotating
    this.indicator = element.querySelector('.knob-face');
    if (!this.indicator) {
      this.indicator = document.createElement('div');
      this.indicator.className = 'knob-face';
      element.appendChild(this.indicator);
    }
    
    // Hide old vector graphics elements
    const oldRing = element.querySelector('.knob-ring');
    if (oldRing) oldRing.style.display = 'none';
    const oldInd = element.querySelector('.knob-indicator');
    if (oldInd) oldInd.style.display = 'none';

    this.valueDisplay = element.nextElementSibling;
    
    this.isDragging = false;
    this.startY = 0;
    this.startValue = 0;
    this.startNorm = 0;
    
    this.setupEvents();
    this.updateUI();
  }
  
  setupEvents() {
    this.element.addEventListener('mousedown', (e) => {
      this.isDragging = true;
      this.startY = e.clientY;
      this.startValue = this.value;
      if (this.element.dataset.scale === 'log') {
        this.startNorm = Math.log(this.value / this.min) / Math.log(this.max / this.min);
      } else {
        this.startNorm = (this.value - this.min) / (this.max - this.min);
      }
      document.addEventListener('mousemove', this.onMouseMove);
      document.addEventListener('mouseup', this.onMouseUp);
      e.preventDefault();
    });
    
    this.element.addEventListener('dblclick', () => {
      this.setValue(this.defaultValue);
    });
    
    this.element.addEventListener('wheel', (e) => {
      const direction = e.deltaY < 0 ? 1 : -1;
      const step = this.step || 1;
      if (this.element.dataset.scale === 'log') {
        const currentNorm = Math.log(this.value / this.min) / Math.log(this.max / this.min);
        const nextNorm = Math.max(0, Math.min(1, currentNorm + direction * 0.02));
        let nextValue = this.min * Math.pow(this.max / this.min, nextNorm);
        if (nextValue >= 1000) {
          nextValue = Math.round(nextValue / 100) * 100;
        } else if (nextValue >= 100) {
          nextValue = Math.round(nextValue / 10) * 10;
        } else {
          nextValue = Math.round(nextValue);
        }
        this.setValue(nextValue);
      } else {
        this.setValue(this.value + direction * step);
      }
      e.preventDefault();
    });
  }
  
  onMouseMove = (e) => {
    if (!this.isDragging) return;
    const dy = this.startY - e.clientY; // drag up to increase
    const pixelsForFullRange = 150; 
    const norm = Math.max(0, Math.min(1, this.startNorm + dy / pixelsForFullRange));
    
    let newValue;
    if (this.element.dataset.scale === 'log') {
      newValue = this.min * Math.pow(this.max / this.min, norm);
    } else {
      const range = this.max - this.min;
      newValue = this.min + norm * range;
    }
    
    if (this.step > 0 && this.element.dataset.scale !== 'log') {
      newValue = Math.round(newValue / this.step) * this.step;
    } else if (this.element.dataset.scale === 'log') {
      if (newValue >= 1000) {
        newValue = Math.round(newValue / 100) * 100;
      } else if (newValue >= 100) {
        newValue = Math.round(newValue / 10) * 10;
      } else {
        newValue = Math.round(newValue);
      }
    }
    
    this.setValue(newValue);
  };
  
  onMouseUp = () => {
    this.isDragging = false;
    document.removeEventListener('mousemove', this.onMouseMove);
    document.removeEventListener('mouseup', this.onMouseUp);
  };
  
  setValue(val) {
    this.value = Math.max(this.min, Math.min(this.max, val));
    if (this.step > 0 && this.element.dataset.scale !== 'log') {
      const precision = (this.step.toString().split('.')[1] || '').length;
      this.value = parseFloat(this.value.toFixed(precision));
    }
    this.element.dataset.value = this.value; // Sync to HTML DOM dataset
    this.updateUI();
    if (this.onChange) {
      this.onChange(this.value);
    }
  }
  
  updateUI() {
    let norm;
    if (this.element.dataset.scale === 'log') {
      norm = Math.log(this.value / this.min) / Math.log(this.max / this.min);
    } else {
      norm = (this.value - this.min) / (this.max - this.min);
    }
    const angle = -135 + norm * 270;
    this.indicator.style.transform = `rotate(${angle}deg)`;
    
    if (this.valueDisplay) {
      const unit = this.element.dataset.unit ?? '';
      
      if (this.element.id === 'knob-fft-size') {
        const FFT_SIZES = [1024, 2048, 4096, 8192, 16384, 32768, 65536];
        this.valueDisplay.textContent = FFT_SIZES[Math.round(this.value)];
      } else {
        let displayVal = this.value;
        let displayedUnit = unit;
        if (unit === 'Hz' && this.value >= 1000) {
          displayVal = (this.value / 1000).toFixed(1);
          displayedUnit = 'kHz';
        } else if (unit === 'Hz') {
          displayVal = Math.round(this.value);
        } else if (this.step < 0.1) {
          displayVal = this.value.toFixed(2);
        } else if (this.step < 1) {
          displayVal = this.value.toFixed(1);
        }
        this.valueDisplay.textContent = `${displayVal}${displayedUnit}`;
      }
    }
  }
}

// Helpers
function showStatus(text, ledColor = 'grey') {
  const statusEl = document.getElementById('generate-status');
  const led = document.getElementById('generate-led');
  if (statusEl) statusEl.textContent = text;
  if (led) led.className = `led led-${ledColor}`;
}

// Update voice counter decorator
const originalPlay = sampler.playNote.bind(sampler);
const originalStop = sampler.stopNote.bind(sampler);
const originalStopAll = sampler.stopAll.bind(sampler);

sampler.playNote = (note) => {
  originalPlay(note);
  updateVoiceCount();
};
sampler.stopNote = (note) => {
  originalStop(note);
};
sampler.stopAll = () => {
  originalStopAll();
};

function updateVoiceCount() {
  const el = document.getElementById('voice-count');
  if (el) {
    const currentDisplay = parseInt(el.textContent) || 0;
    const activeHeldCount = sampler.activeVoices.size;
    el.textContent = Math.max(currentDisplay, activeHeldCount);
  }
}

// Periodic voice count polling when running inside Tauri
if (isTauri) {
  setInterval(async () => {
    try {
      const { invoke } = window.__TAURI__.core;
      const count = await invoke('get_active_voice_count');
      const el = document.getElementById('voice-count');
      if (el) {
        // Prevent async lag from flickering the count downwards
        const activeHeldCount = sampler.activeVoices.size;
        el.textContent = Math.max(count, activeHeldCount);
      }
    } catch (e) {
      // Ignore
    }
  }, 100);
}

function alignKeyBackgrounds() {
  const appContainer = document.querySelector('.app-container');
  if (!appContainer) return;
  const appRect = appContainer.getBoundingClientRect();
  const keys = document.querySelectorAll('.key');
  
  keys.forEach(key => {
    const keyRect = key.getBoundingClientRect();
    const xOffset = keyRect.left - appRect.left;
    const yOffset = keyRect.top - appRect.top;
    
    key.style.backgroundImage = "url('assets/skin-body.webp')";
    key.style.backgroundSize = `${appRect.width}px ${appRect.height}px`;
    key.style.backgroundPosition = `-${xOffset}px -${yOffset}px`;
  });
}

// Initialize Custom Knobs
document.addEventListener('DOMContentLoaded', () => {
  // Align spliced keyboard keys backgrounds
  alignKeyBackgrounds();
  window.addEventListener('resize', alignKeyBackgrounds);
  setTimeout(alignKeyBackgrounds, 100);
  setTimeout(alignKeyBackgrounds, 500);

  // Sampler ADSR
  const updateADSR = () => sampler.setADSR();
  new Knob(document.getElementById('knob-attack'), updateADSR);
  new Knob(document.getElementById('knob-decay'), updateADSR);
  new Knob(document.getElementById('knob-sustain'), updateADSR);
  new Knob(document.getElementById('knob-release'), updateADSR);
  new Knob(document.getElementById('knob-volume'), (val) => sampler.setVolume(val));
  new Knob(document.getElementById('knob-lpf'), (val) => sampler.setLpfCutoff(val));
  new Knob(document.getElementById('knob-hpf'), (val) => sampler.setHpfCutoff(val));
  new Knob(document.getElementById('knob-filter-env'), (val) => sampler.setFilterEnv(val));

  // Initialize other knobs (DSP parameters)
  document.querySelectorAll('.knob').forEach(el => {
    if (!el.id.startsWith('knob-attack') && 
        !el.id.startsWith('knob-decay') && 
        !el.id.startsWith('knob-sustain') && 
        !el.id.startsWith('knob-release') && 
        !el.id.startsWith('knob-volume') &&
        !el.id.startsWith('knob-lpf') &&
        !el.id.startsWith('knob-hpf') &&
        !el.id.startsWith('knob-filter-env')) {
      new Knob(el);
    }
  });

  // Connect checkboxes & selects
  const loopCheck = document.getElementById('loop-checkbox');
  const loopToggleBtn = document.getElementById('loop-toggle-btn');
  const loopSelector = document.getElementById('loop-mode-selector');

  if (loopCheck) {
    loopCheck.addEventListener('change', (e) => sampler.setLoop(e.target.checked));
  }

  if (loopToggleBtn && loopSelector && loopCheck) {
    loopToggleBtn.addEventListener('click', () => {
      const active = loopToggleBtn.classList.toggle('active');
      if (active) {
        loopSelector.classList.add('active');
      } else {
        loopSelector.classList.remove('active');
      }
      loopCheck.checked = active;
      loopCheck.dispatchEvent(new Event('change'));
    });
  }

  // Connect Grid Snap controls
  const snapCheck = document.getElementById('snap-checkbox');
  const snapToggleBtn = document.getElementById('snap-toggle-btn');

  if (snapToggleBtn) {
    snapToggleBtn.addEventListener('click', () => {
      // Snap only works in granular mode
      const isGranular = document.getElementById('pitch-granular-btn')?.classList.contains('active') ?? false;
      if (!isGranular) return;

      gridSnapEnabled = !gridSnapEnabled;
      if (gridSnapEnabled) {
        snapToggleBtn.classList.add('active');
      } else {
        snapToggleBtn.classList.remove('active');
      }
      if (snapCheck) {
        snapCheck.checked = gridSnapEnabled;
      }
      if (generatedSamples) {
        drawWaveform(generatedSamples);
      }
    });
  }

  // Connect manual BPM input
  const bpmInput = document.getElementById('bpm-input');
  if (bpmInput) {
    bpmInput.addEventListener('change', (e) => {
      let val = parseFloat(e.target.value);
      if (isNaN(val) || val <= 0) val = 120.0;
      detectedBpm = Math.max(20.0, Math.min(300.0, val));
      bpmInput.value = Math.round(detectedBpm);
      if (generatedSamples) {
        drawWaveform(generatedSamples);
      }
    });
  }

  // Connect grid offset input
  const gridOffsetInput = document.getElementById('grid-offset-input');
  if (gridOffsetInput) {
    gridOffsetInput.addEventListener('input', (e) => {
      let val = parseFloat(e.target.value);
      if (isNaN(val)) val = 0.0;
      gridOffset = val / 1000.0; // convert ms to seconds
      if (generatedSamples) {
        drawWaveform(generatedSamples);
      }
    });
    gridOffsetInput.addEventListener('change', (e) => {
      let val = parseFloat(e.target.value);
      if (isNaN(val)) val = 0.0;
      gridOffsetInput.value = Math.round(val);
    });
  }

  // Connect Grid division select
  const divisionSelect = document.getElementById('grid-division-select');
  if (divisionSelect) {
    divisionSelect.addEventListener('change', (e) => {
      gridDivision = parseInt(e.target.value) || 1;
      if (generatedSamples) {
        drawWaveform(generatedSamples);
      }
    });
  }

  const rootSelect = document.getElementById('root-note-select');
  if (rootSelect) {
    rootSelect.addEventListener('change', (e) => sampler.setRootNote(parseInt(e.target.value)));
  }

  // Setup file choose action
  const dropZone = document.getElementById('drop-zone');
  if (dropZone) {
    dropZone.addEventListener('click', selectFile);
  }

  // Hook Mode buttons
  const modeMeanBtn = document.getElementById('mode-mean-btn');
  const modeDenseBtn = document.getElementById('mode-dense-btn');
  if (modeMeanBtn && modeDenseBtn) {
    modeMeanBtn.addEventListener('click', () => {
      modeMeanBtn.classList.add('active');
      modeDenseBtn.classList.remove('active');
      mode = "mean";
    });
    modeDenseBtn.addEventListener('click', () => {
      modeDenseBtn.classList.add('active');
      modeMeanBtn.classList.remove('active');
      mode = "rms";
    });
  }

  // Hook Contrast button
  const contrastBtn = document.getElementById('contrast-toggle-btn');
  if (contrastBtn) {
    contrastBtn.addEventListener('click', () => {
      contrastBtn.classList.toggle('active');
      contrastEnabled = contrastBtn.classList.contains('active');
    });
  }

  // Hook Mono button
  const monoBtn = document.getElementById('mono-toggle-btn');
  if (monoBtn) {
    monoBtn.addEventListener('click', async () => {
      monoBtn.classList.toggle('active');
      monoEnabled = monoBtn.classList.contains('active');
      await sampler.setMono(monoEnabled);
    });
  }

  // Hook Pitch shift mode buttons
  const pitchResampleBtn = document.getElementById('pitch-resample-btn');
  const pitchGranularBtn = document.getElementById('pitch-granular-btn');
  const stretchSelector = document.getElementById('stretch-mode-selector');
  const loopFadeSelect = document.getElementById('loop-fade-select');

  if (pitchResampleBtn && pitchGranularBtn && stretchSelector) {
    pitchResampleBtn.addEventListener('click', async () => {
      pitchResampleBtn.classList.add('active');
      pitchGranularBtn.classList.remove('active');
      stretchSelector.classList.remove('active');
      await sampler.setGranularMode(false);
      // Redraw waveform to hide grid lines (since snap only works in STRETCH)
      if (generatedSamples) {
        drawWaveform(generatedSamples);
      }
    });
    pitchGranularBtn.addEventListener('click', async () => {
      pitchGranularBtn.classList.add('active');
      pitchResampleBtn.classList.remove('active');
      stretchSelector.classList.add('active');
      await sampler.setGranularMode(true);
      // Redraw waveform to show grid lines if SNAP is enabled
      if (generatedSamples) {
        drawWaveform(generatedSamples);
      }
    });
  }

  const stretchSpeedSlider = document.getElementById('stretch-speed-slider');
  const stretchSpeedVal = document.getElementById('stretch-speed-val');
  if (stretchSpeedSlider && stretchSpeedVal) {
    stretchSpeedSlider.addEventListener('input', async (e) => {
      const speed = mapSliderToSpeed(e.target.value);
      stretchSpeedVal.textContent = `${speed.toFixed(2)}x`;
      await sampler.setGranularSpeed(speed);
    });

    stretchSpeedSlider.addEventListener('dblclick', async () => {
      stretchSpeedSlider.value = 68;
      const speed = mapSliderToSpeed(68);
      stretchSpeedVal.textContent = `${speed.toFixed(2)}x`;
      await sampler.setGranularSpeed(speed);
    });
  }

  if (loopFadeSelect) {
    loopFadeSelect.addEventListener('change', async (e) => {
      await sampler.setLoopFade(parseFloat(e.target.value));
    });
  }

  // Hook Octave buttons
  const octDownBtn = document.getElementById('octave-down-btn');
  const octUpBtn = document.getElementById('octave-up-btn');
  if (octDownBtn && octUpBtn) {
    octDownBtn.addEventListener('click', () => {
      if (octave > 1) {
        sampler.stopAll();
        octave--;
        updateOctaveDisplay();
      }
    });
    octUpBtn.addEventListener('click', () => {
      if (octave < 7) {
        sampler.stopAll();
        octave++;
        updateOctaveDisplay();
      }
    });
  }

  // Hook Keyboard mouse triggers
  setupKeyboardMouseEvents();
  
  // Connect MIDI listeners
  setupMIDI();

  // Hook Generate Button
  const genBtn = document.getElementById('generate-btn');
  if (genBtn) {
    genBtn.addEventListener('click', generatePad);
  }

  // Hook Use Raw Button
  const useRawBtn = document.getElementById('use-raw-btn');
  if (useRawBtn) {
    useRawBtn.addEventListener('click', useRawAudio);
  }

  // Hook Reverse Button
  const reverseBtn = document.getElementById('reverse-btn');
  if (reverseBtn) {
    reverseBtn.addEventListener('click', toggleReverse);
  }

  // Hook Export Button
  const expBtn = document.getElementById('export-btn');
  if (expBtn) {
    expBtn.addEventListener('click', exportPad);
  }

  // Waveform range selection drag logic
  const container = document.getElementById('waveform-container');
  const handleStart = document.getElementById('waveform-handle-start');
  const handleEnd = document.getElementById('waveform-handle-end');
  const overlayStart = document.getElementById('waveform-inactive-start');
  const overlayEnd = document.getElementById('waveform-inactive-end');

  let draggingHandle = null;

  function updateRangeVisuals() {
    const startPctVisible = (startPercent - viewStart) / (viewEnd - viewStart);
    const endPctVisible = (endPercent - viewStart) / (viewEnd - viewStart);

    if (handleStart) handleStart.style.left = `${startPctVisible * 100}%`;
    if (handleEnd) handleEnd.style.left = `${endPctVisible * 100}%`;
    if (overlayStart) overlayStart.style.width = `${Math.max(0, startPctVisible) * 100}%`;
    if (overlayEnd) {
      const rightPct = Math.max(0, 1.0 - endPctVisible);
      overlayEnd.style.width = `${rightPct * 100}%`;
    }
  }

  // Expose visuals updater globally for resetting
  window.updateRangeVisualsGlobal = updateRangeVisuals;

  function handleDrag(clientX) {
    if (!container) return;
    const rect = container.getBoundingClientRect();
    let pct = (clientX - rect.left) / rect.width;
    pct = Math.max(0.0, Math.min(1.0, pct));

    // Convert screen percentage back to actual buffer percentage
    let actualPct = viewStart + pct * (viewEnd - viewStart);

    // Grid snapping if enabled and granular mode is active
    const isGranular = document.getElementById('pitch-granular-btn')?.classList.contains('active') ?? false;
    if (gridSnapEnabled && isGranular && generatedSamples && generatedSamples[0]) {
      const totalFrames = generatedSamples[0].length;
      const totalDuration = totalFrames / generatedSampleRate;
      const beatDuration = 60.0 / detectedBpm;
      const stepDuration = beatDuration / gridDivision;
      const stepPct = stepDuration / totalDuration;
      const offsetPct = gridOffset / totalDuration;
      
      if (stepPct > 0.0) {
        const relativePct = actualPct - offsetPct;
        const snappedRelativePct = Math.round(relativePct / stepPct) * stepPct;
        actualPct = offsetPct + snappedRelativePct;
      }
    }

    // Calculate minimum gap based on sample length (minimum 100 samples or 0.00001 fraction)
    const totalFrames = (generatedSamples && generatedSamples[0]) ? generatedSamples[0].length : 44100;
    const minGap = Math.max(0.00001, 100 / totalFrames);

    if (draggingHandle === 'start') {
      startPercent = Math.max(0.0, Math.min(actualPct, endPercent - minGap));
    } else if (draggingHandle === 'end') {
      endPercent = Math.min(1.0, Math.max(actualPct, startPercent + minGap));
    }
    updateRangeVisuals();
    sampler.updateRange(startPercent, endPercent);
  }

  const onMouseDown = (type) => (e) => {
    draggingHandle = type;
    document.addEventListener('mousemove', onMouseMove);
    document.addEventListener('mouseup', onMouseUp);
    e.preventDefault();
  };

  const onMouseMove = (e) => {
    if (draggingHandle) {
      handleDrag(e.clientX);
    }
  };

  const onMouseUp = () => {
    draggingHandle = null;
    document.removeEventListener('mousemove', onMouseMove);
    document.removeEventListener('mouseup', onMouseUp);
  };

  const onTouchStart = (type) => (e) => {
    draggingHandle = type;
    document.addEventListener('touchmove', onTouchMove);
    document.addEventListener('touchend', onTouchEnd);
    if (e.cancelable) e.preventDefault();
  };

  const onTouchMove = (e) => {
    if (draggingHandle && e.touches.length > 0) {
      handleDrag(e.touches[0].clientX);
    }
  };

  const onTouchEnd = () => {
    draggingHandle = null;
    document.removeEventListener('touchmove', onTouchMove);
    document.removeEventListener('touchend', onTouchEnd);
  };

  if (handleStart && handleEnd) {
    handleStart.addEventListener('mousedown', onMouseDown('start'));
    handleEnd.addEventListener('mousedown', onMouseDown('end'));
    handleStart.addEventListener('touchstart', onTouchStart('start'));
    handleEnd.addEventListener('touchstart', onTouchStart('end'));
  }



  // Real-time playback cursors update loop (spawns multiple cursors per note)
  const activeCursorsList = []; // Array of DOM elements
  const noteToColorIndex = new Map(); // note -> colorIndex
  
  const PLAYHEAD_COLORS = [
    '#ff9c3a', // warm amber (level 1 / standard)
    '#ffd043', // gold/yellow (level 2)
    '#d37a6b', // terracotta/lavender (level 3)
    '#ffd3b6', // coral (level 4)
    '#5fe8d4', // cyan-mint (level 5)
    '#b39cff', // light purple (level 6)
    '#ff7da2', // pink (level 7)
    '#9cf06d'  // lime (level 8)
  ];

  function midiNoteToName(note) {
    const noteNames = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    const pitch = note % 12;
    const octave = Math.floor(note / 12) - 1;
    return `${noteNames[pitch]}${octave}`;
  }

  async function updatePlayheadLoop() {
    if (isTauri && generatedSamples && container) {
      try {
        const playheads = await sampler.getPlayheads(); // Array of [note, ratio]
        const notesReceived = new Set();
        
        for (let i = 0; i < playheads.length; i++) {
          const note = playheads[i][0];
          notesReceived.add(note);
        }
        
        // 1. Clean up color assignments for notes that are no longer active
        for (const note of noteToColorIndex.keys()) {
          if (!notesReceived.has(note)) {
            noteToColorIndex.delete(note);
          }
        }
        
        // 2. Assign color index to new active notes
        for (const note of notesReceived) {
          if (!noteToColorIndex.has(note)) {
            const occupied = new Set(noteToColorIndex.values());
            let colorIndex = 0;
            while (occupied.has(colorIndex)) {
              colorIndex++;
            }
            noteToColorIndex.set(note, colorIndex);
          }
        }
        
        // Ensure we have exactly playheads.length DOM elements in activeCursorsList
        while (activeCursorsList.length < playheads.length) {
          const cursorEl = document.createElement('div');
          cursorEl.className = 'playback-cursor';
          
          const labelEl = document.createElement('span');
          labelEl.className = 'playback-cursor-label';
          cursorEl.appendChild(labelEl);
          
          container.appendChild(cursorEl);
          activeCursorsList.push(cursorEl);
        }
        while (activeCursorsList.length > playheads.length) {
          const cursorEl = activeCursorsList.pop();
          cursorEl.remove();
        }
        
        // Update positions and colors of the DOM elements
        for (let i = 0; i < playheads.length; i++) {
          const [note, ratio] = playheads[i];
          const cursorEl = activeCursorsList[i];
          
          // Assign color based on the assigned level index
          const colorIdx = noteToColorIndex.get(note) ?? 0;
          const color = PLAYHEAD_COLORS[colorIdx % PLAYHEAD_COLORS.length];
          cursorEl.style.backgroundColor = color;
          cursorEl.style.boxShadow = `0 0 6px ${color}`;
          
          const labelEl = cursorEl.querySelector('.playback-cursor-label');
          if (labelEl) {
            labelEl.textContent = midiNoteToName(note);
            labelEl.style.color = color;
          }
          
          const ratioVisible = (ratio - viewStart) / (viewEnd - viewStart);
          cursorEl.style.left = `${ratioVisible * 100}%`;
          cursorEl.style.display = 'block';
        }
      } catch (e) {
        console.error("Error updating playheads:", e);
        clearAllCursors();
      }
    } else {
      clearAllCursors();
    }
    requestAnimationFrame(updatePlayheadLoop);
  }

  function clearAllCursors() {
    while (activeCursorsList.length > 0) {
      const cursorEl = activeCursorsList.pop();
      cursorEl.remove();
    }
    noteToColorIndex.clear();
  }
  
  // Clean up cursors on new sample load too
  window.clearAllCursorsGlobal = clearAllCursors;
  
  requestAnimationFrame(updatePlayheadLoop);

  // Zooming with mouse wheel on the canvas
  const canvas = document.getElementById('waveform-canvas');
  if (canvas) {
    canvas.addEventListener('wheel', (e) => {
      if (!generatedSamples) return;
      e.preventDefault();
      
      if (e.ctrlKey) {
        // Vertical Zoom ONLY
        if (e.deltaY < 0) {
          waveformVerticalScale *= 1.15;
        } else {
          waveformVerticalScale /= 1.15;
        }
        waveformVerticalScale = Math.max(0.2, Math.min(50.0, waveformVerticalScale));
        drawWaveform(generatedSamples);
        return;
      }
      
      // Horizontal Zoom ONLY
      const rect = canvas.getBoundingClientRect();
      const mouseX = e.clientX - rect.left;
      const mousePct = mouseX / rect.width;
      
      // Target position in the actual buffer
      const actualPct = viewStart + mousePct * (viewEnd - viewStart);
      
      const w = viewEnd - viewStart;
      // Zoom in/out factor
      const zoomRatio = e.deltaY < 0 ? 0.85 : 1.15;
      let newW = w * zoomRatio;
      
      // Clamp view width: minimum 0.005 (0.5%), maximum 1.0 (100%)
      newW = Math.max(0.005, Math.min(1.0, newW));
      
      // Calculate new start/end keeping the mouse pointer at the same relative position
      viewStart = actualPct - mousePct * newW;
      viewEnd = viewStart + newW;
      
      // Clamp bounds and adjust window shift
      if (viewStart < 0.0) {
        viewStart = 0.0;
        viewEnd = newW;
      }
      if (viewEnd > 1.0) {
        viewEnd = 1.0;
        viewStart = 1.0 - newW;
      }
      
      // Ensure absolute bounds clamping
      viewStart = Math.max(0.0, Math.min(1.0 - newW, viewStart));
      viewEnd = Math.max(newW, Math.min(1.0, viewEnd));
      
      // Redraw everything
      drawWaveform(generatedSamples);
      updateRangeVisuals();
    }, { passive: false });

    // Grab-to-drag horizontal panning on the canvas
    let isPanning = false;
    let panStartX = 0;
    let panStartViewStart = 0;
    let panStartViewEnd = 0;

    canvas.addEventListener('mousedown', (e) => {
      if (!generatedSamples) return;
      // Only pan with left click
      if (e.button !== 0) return;
      
      isPanning = true;
      panStartX = e.clientX;
      panStartViewStart = viewStart;
      panStartViewEnd = viewEnd;
      
      canvas.style.cursor = 'grabbing';
      
      document.addEventListener('mousemove', onCanvasMouseMove);
      document.addEventListener('mouseup', onCanvasMouseUp);
      e.preventDefault();
    });

    function onCanvasMouseMove(e) {
      if (!isPanning) return;
      const rect = canvas.getBoundingClientRect();
      const dx = e.clientX - panStartX;
      const deltaPct = dx / rect.width;
      const bufferDelta = deltaPct * (panStartViewEnd - panStartViewStart);
      
      let newViewStart = panStartViewStart - bufferDelta;
      let newViewEnd = panStartViewEnd - bufferDelta;
      const w = panStartViewEnd - panStartViewStart;
      
      if (newViewStart < 0.0) {
        newViewStart = 0.0;
        newViewEnd = w;
      }
      if (newViewEnd > 1.0) {
        newViewEnd = 1.0;
        newViewStart = 1.0 - w;
      }
      
      viewStart = Math.max(0.0, Math.min(1.0 - w, newViewStart));
      viewEnd = Math.max(w, Math.min(1.0, newViewEnd));
      
      drawWaveform(generatedSamples);
      updateRangeVisuals();
    }

    function onCanvasMouseUp() {
      isPanning = false;
      canvas.style.cursor = '';
      document.removeEventListener('mousemove', onCanvasMouseMove);
      document.removeEventListener('mouseup', onCanvasMouseUp);
    }
  }

  // Setup Drag and Drop
  setupDragAndDrop();
});

// File Dialog selection
async function selectFile() {
  if (!isTauri) {
    showStatus("Running in browser. Drag-drop/native file dialog requires Tauri.", "red");
    return;
  }
  try {
    const dialog = window.__TAURI__.plugins?.dialog || window.__TAURI__.dialog;
    if (!dialog) {
      showStatus("Tauri Dialog plugin not found.", "red");
      return;
    }
    const selected = await dialog.open({
      multiple: false,
      filters: [{
        name: 'Audio Files',
        extensions: ['wav', 'flac', 'ogg', 'mp3', 'm4a']
      }]
    });
    if (selected) {
      selectedFilePath = selected;
      const fileName = selected.split(/[\\/]/).pop();
      document.getElementById('selected-file-name').textContent = fileName;
      showStatus(`Selected: ${fileName}`, "yellow");
      useRawAudio();
    }
  } catch (err) {
    showStatus("File selection error: " + err, "red");
  }
}

// Drag & drop setup
function setupDragAndDrop() {
  const dropZone = document.getElementById('drop-zone');
  if (!dropZone) return;

  try {
    if (isTauri && window.__TAURI__.window) {
      const { getCurrentWindow } = window.__TAURI__.window;
      const appWindow = getCurrentWindow();
      appWindow.onDragDropEvent((event) => {
        if (event.payload.type === 'hover') {
          dropZone.classList.add('dragover');
        } else if (event.payload.type === 'drop') {
          dropZone.classList.remove('dragover');
          if (event.payload.paths && event.payload.paths.length > 0) {
            selectedFilePath = event.payload.paths[0];
            const fileName = selectedFilePath.split(/[\\/]/).pop();
            document.getElementById('selected-file-name').textContent = fileName;
            showStatus(`Selected dropped: ${fileName}`, "yellow");
            useRawAudio();
          }
        } else if (event.payload.type === 'cancelled') {
          dropZone.classList.remove('dragover');
        }
      });
      return;
    }
  } catch (e) {
    console.warn("Tauri drag-drop not loaded. Falling back to HTML5 drag-drop.", e);
  }

  // Standard HTML drag drop
  dropZone.addEventListener('dragover', (e) => {
    e.preventDefault();
    dropZone.classList.add('dragover');
  });
  dropZone.addEventListener('dragleave', () => {
    dropZone.classList.remove('dragover');
  });
  dropZone.addEventListener('drop', (e) => {
    e.preventDefault();
    dropZone.classList.remove('dragover');
    if (e.dataTransfer.files.length > 0) {
      const file = e.dataTransfer.files[0];
      selectedFilePath = file.path || file.name;
      document.getElementById('selected-file-name').textContent = file.name;
      showStatus(`Dropped: ${file.name} (web preview)`, "yellow");
      if (isTauri) {
        useRawAudio();
      }
    }
  });
}

// Generate Pad Call
async function generatePad() {
  if (!selectedFilePath) {
    showStatus("Please select a source audio file first.", "red");
    return;
  }
  if (!isTauri) {
    showStatus("Synthesis requires the Tauri Rust/Python backend.", "red");
    return;
  }
  
  const genBtn = document.getElementById('generate-btn');
  genBtn.disabled = true;
  showStatus("Processing...", "yellow");
  
  try {
    const { invoke } = window.__TAURI__.core;
    
    // Retrieve values from Knobs
    const duration = parseFloat(document.getElementById('knob-duration').dataset.value);
    const knobFftIndex = parseFloat(document.getElementById('knob-fft-size').dataset.value);
    const hopPercent = parseFloat(document.getElementById('knob-hop').dataset.value);
    const threshold = parseFloat(document.getElementById('knob-threshold').dataset.value) / 100.0;
    const boostExp = parseFloat(document.getElementById('knob-boost').dataset.value);
    const suppressExp = parseFloat(document.getElementById('knob-suppress').dataset.value);
    const fade = parseFloat(document.getElementById('knob-fade').dataset.value);
    const seed = parseInt(document.getElementById('knob-seed').dataset.value);
    
    const FFT_SIZES = [1024, 2048, 4096, 8192, 16384, 32768, 65536];
    const fftSize = FFT_SIZES[Math.round(knobFftIndex)];
    
    const result = await invoke('process_audio_file', {
      inputPath: selectedFilePath,
      fftSize: fftSize,
      hopPercent: hopPercent,
      mode: mode,
      contrast: contrastEnabled,
      threshold: threshold,
      boostExp: boostExp,
      suppressExp: suppressExp,
      frameWeighting: false,
      tonalThreshold: 0.5,
      frameWeightPower: 2.0,
      fade: fade,
      seed: seed,
      maxSeconds: null,
      duration: duration
    });
    
    generatedSamples = result.samples;
    generatedSampleRate = result.sampleRate || result.sample_rate;
    
    detectedBpm = result.detectedBpm || result.detected_bpm || 120.0;
    const bpmInput = document.getElementById('bpm-input');
    if (bpmInput) {
      bpmInput.value = Math.round(detectedBpm);
    }
    
    gridOffset = result.gridOffset || 0.0;
    const gridOffsetInput = document.getElementById('grid-offset-input');
    if (gridOffsetInput) {
      gridOffsetInput.value = Math.round(gridOffset * 1000.0);
    }
    
    // Sync all parameters to the native backend sampler on load
    const getKnobValue = (id, def) => {
      const el = document.getElementById(id);
      if (!el) return def;
      const val = parseFloat(el.getAttribute('data-value'));
      return isNaN(val) ? def : val;
    };
    
    await sampler.setADSR();
    await sampler.setVolume(getKnobValue('knob-volume', 0.8));
    await sampler.setLpfCutoff(getKnobValue('knob-lpf', 20000.0));
    await sampler.setHpfCutoff(getKnobValue('knob-hpf', 20.0));
    await sampler.setFilterEnv(getKnobValue('knob-filter-env', 0.0));
    await sampler.setRootNote(parseInt(document.getElementById('root-note-select')?.value ?? 60));
    await sampler.setReverse(reverseEnabled);
    await sampler.setMono(monoEnabled);
    const isLooping = document.getElementById('loop-checkbox')?.checked ?? true;
    await sampler.setLoop(isLooping);
    const loopToggleBtn = document.getElementById('loop-toggle-btn');
    const loopSelector = document.getElementById('loop-mode-selector');
    if (loopToggleBtn && loopSelector) {
      if (isLooping) {
        loopToggleBtn.classList.add('active');
        loopSelector.classList.add('active');
      } else {
        loopToggleBtn.classList.remove('active');
        loopSelector.classList.remove('active');
      }
    }
    
    const isGranular = document.getElementById('pitch-granular-btn')?.classList.contains('active') ?? false;
    await sampler.setGranularMode(isGranular);
    
    await sampler.setGranularBufferSize(2048);

    const sliderEl = document.getElementById('stretch-speed-slider');
    const granularSpeed = mapSliderToSpeed(sliderEl ? sliderEl.value : 68);
    await sampler.setGranularSpeed(granularSpeed);
    
    const loopFadeMs = parseFloat(document.getElementById('loop-fade-select')?.value ?? 50.0);
    await sampler.setLoopFade(loopFadeMs);
    
    // Reset ranges on JS side
    startPercent = 0.0;
    endPercent = 1.0;
    viewStart = 0.0;
    viewEnd = 1.0;
    if (window.updateRangeVisualsGlobal) {
      window.updateRangeVisualsGlobal();
    }
    if (window.clearAllCursorsGlobal) {
      window.clearAllCursorsGlobal();
    }
    await sampler.updateRange(0.0, 1.0);
    
    // Render visual waveform
    drawWaveform(result.samples);
    document.getElementById('waveform-placeholder').style.display = 'none';
    
    // Enable export
    document.getElementById('export-btn').disabled = false;
    
    showStatus("Spectral pad ready!", "green");
  } catch (err) {
    showStatus("Synthesis failed: " + err, "red");
    console.error(err);
  } finally {
    genBtn.disabled = false;
  }
}

async function useRawAudio() {
  if (!selectedFilePath) {
    showStatus("Please select a source audio file first.", "red");
    return;
  }
  if (!isTauri) {
    showStatus("Raw loading requires the Tauri Rust backend.", "red");
    return;
  }
  
  const useRawBtn = document.getElementById('use-raw-btn');
  useRawBtn.disabled = true;
  showStatus("Loading raw...", "yellow");
  
  try {
    const result = await sampler.loadRawAudioFile(selectedFilePath, null);
    
    generatedSamples = result.samples;
    generatedSampleRate = result.sampleRate || result.sample_rate;
    
    detectedBpm = result.detectedBpm || result.detected_bpm || 120.0;
    const bpmInput = document.getElementById('bpm-input');
    if (bpmInput) {
      bpmInput.value = Math.round(detectedBpm);
    }
    
    gridOffset = result.gridOffset || 0.0;
    const gridOffsetInput = document.getElementById('grid-offset-input');
    if (gridOffsetInput) {
      gridOffsetInput.value = Math.round(gridOffset * 1000.0);
    }
    
    // Sync all parameters to the native backend sampler on load
    const getKnobValue = (id, def) => {
      const el = document.getElementById(id);
      if (!el) return def;
      const val = parseFloat(el.getAttribute('data-value'));
      return isNaN(val) ? def : val;
    };
    
    await sampler.setADSR();
    await sampler.setVolume(getKnobValue('knob-volume', 0.8));
    await sampler.setLpfCutoff(getKnobValue('knob-lpf', 20000.0));
    await sampler.setHpfCutoff(getKnobValue('knob-hpf', 20.0));
    await sampler.setFilterEnv(getKnobValue('knob-filter-env', 0.0));
    await sampler.setRootNote(parseInt(document.getElementById('root-note-select')?.value ?? 60));
    await sampler.setReverse(reverseEnabled);
    await sampler.setMono(monoEnabled);
    const isLooping = document.getElementById('loop-checkbox')?.checked ?? true;
    await sampler.setLoop(isLooping);
    const loopToggleBtn = document.getElementById('loop-toggle-btn');
    const loopSelector = document.getElementById('loop-mode-selector');
    if (loopToggleBtn && loopSelector) {
      if (isLooping) {
        loopToggleBtn.classList.add('active');
        loopSelector.classList.add('active');
      } else {
        loopToggleBtn.classList.remove('active');
        loopSelector.classList.remove('active');
      }
    }
    
    const isGranular = document.getElementById('pitch-granular-btn')?.classList.contains('active') ?? false;
    await sampler.setGranularMode(isGranular);
    
    await sampler.setGranularBufferSize(2048);

    const sliderEl = document.getElementById('stretch-speed-slider');
    const granularSpeed = mapSliderToSpeed(sliderEl ? sliderEl.value : 68);
    await sampler.setGranularSpeed(granularSpeed);
    
    const loopFadeMs = parseFloat(document.getElementById('loop-fade-select')?.value ?? 50.0);
    await sampler.setLoopFade(loopFadeMs);
    
    // Reset ranges on JS side
    startPercent = 0.0;
    endPercent = 1.0;
    viewStart = 0.0;
    viewEnd = 1.0;
    if (window.updateRangeVisualsGlobal) {
      window.updateRangeVisualsGlobal();
    }
    if (window.clearAllCursorsGlobal) {
      window.clearAllCursorsGlobal();
    }
    await sampler.updateRange(0.0, 1.0);
    
    // Render visual waveform
    drawWaveform(result.samples);
    document.getElementById('waveform-placeholder').style.display = 'none';
    
    // Enable export
    document.getElementById('export-btn').disabled = false;
    
    showStatus("Raw sample loaded!", "green");
  } catch (err) {
    showStatus("Loading failed: " + err, "red");
    console.error(err);
  } finally {
    useRawBtn.disabled = false;
  }
}

async function toggleReverse() {
  if (!isTauri) return;
  reverseEnabled = !reverseEnabled;
  const reverseBtn = document.getElementById('reverse-btn');
  if (reverseBtn) {
    if (reverseEnabled) {
      reverseBtn.classList.add('active');
    } else {
      reverseBtn.classList.remove('active');
    }
  }
  await sampler.setReverse(reverseEnabled);
}

// Export WAV
async function exportPad() {
  if (!generatedSamples || !isTauri) return;
  
  try {
    const dialog = window.__TAURI__.plugins?.dialog || window.__TAURI__.dialog;
    if (!dialog) {
      showStatus("Tauri Dialog plugin not found.", "red");
      return;
    }
    
    const destPath = await dialog.save({
      title: 'Export Pad as WAV',
      filters: [{
        name: 'WAV Audio',
        extensions: ['wav']
      }],
      defaultPath: 'ambient_pad.wav'
    });
    
    if (destPath) {
      const { invoke } = window.__TAURI__.core;
      await invoke('export_wav_file', {
        samples: generatedSamples,
        sampleRate: generatedSampleRate,
        outputPath: destPath
      });
      showStatus(`Exported successfully to: ${destPath.split(/[\\/]/).pop()}`, "green");
    }
  } catch (err) {
    showStatus("Export failed: " + err, "red");
    console.error(err);
  }
}

// Waveform Canvas Renderer
function drawWaveform(samples) {
  const canvas = document.getElementById('waveform-canvas');
  if (!canvas) return;
  const ctx = canvas.getContext('2d');
  
  ctx.clearRect(0, 0, canvas.width, canvas.height);
  
  // Center grid line
  ctx.strokeStyle = '#2d2d2d';
  ctx.lineWidth = 1;
  ctx.beginPath();
  ctx.moveTo(0, canvas.height / 2);
  ctx.lineTo(canvas.width, canvas.height / 2);
  ctx.stroke();
  
  if (!samples || samples.length === 0) return;
  
  const left = samples[0];
  const right = samples[1] || left;
  const len = left.length;
  if (len === 0) return;
  
  ctx.strokeStyle = getComputedStyle(document.documentElement).getPropertyValue('--pastel-mint').trim() || '#ff9c3a';
  ctx.lineWidth = 1.5;
  ctx.beginPath();
  
  const startSample = Math.floor(viewStart * len);
  const endSample = Math.min(len, Math.ceil(viewEnd * len));
  const visibleLen = endSample - startSample;
  
  if (visibleLen <= 0) return;
  
  const samplesPerPixel = visibleLen / canvas.width;
  
  if (samplesPerPixel > 1.0) {
    // Standard min-max envelope drawing for high density
    for (let i = 0; i < canvas.width; i++) {
      const startIdx = startSample + Math.floor(i * samplesPerPixel);
      const endIdx = startSample + Math.floor((i + 1) * samplesPerPixel);
      let min = 1.0;
      let max = -1.0;
      for (let idx = startIdx; idx < endIdx; idx++) {
        if (idx >= len) break;
        const val = (left[idx] + right[idx]) / 2;
        if (val < min) min = val;
        if (val > max) max = val;
      }
      if (min > max) {
        min = 0.0;
        max = 0.0;
      }
      const scaledMin = min * waveformVerticalScale;
      const scaledMax = max * waveformVerticalScale;
      const y1 = ((scaledMin + 1) / 2) * canvas.height;
      const y2 = ((scaledMax + 1) / 2) * canvas.height;
      ctx.moveTo(i, y1);
      ctx.lineTo(i, y2);
    }
  } else {
    // Zoomed-in line drawing for individual samples
    let first = true;
    for (let i = 0; i < canvas.width; i++) {
      const idx = startSample + Math.floor(i * samplesPerPixel);
      if (idx >= len) break;
      const val = (left[idx] + right[idx]) / 2;
      const scaledVal = val * waveformVerticalScale;
      const y = ((scaledVal + 1) / 2) * canvas.height;
      if (first) {
        ctx.moveTo(i, y);
        first = false;
      } else {
        ctx.lineTo(i, y);
      }
    }
  }
  ctx.stroke();

  // Draw Grid lines if SNAP is active and granular mode is active
  const isGranular = document.getElementById('pitch-granular-btn')?.classList.contains('active') ?? false;
  if (gridSnapEnabled && isGranular && detectedBpm > 0 && samples && samples[0]) {
    const totalFrames = samples[0].length;
    const totalDuration = totalFrames / generatedSampleRate;
    const beatDuration = 60.0 / detectedBpm;
    const stepDuration = beatDuration / gridDivision;
    
    // We draw grid lines starting from gridOffset.
    // Calculate the minimum integer k such that gridOffset + k * stepDuration >= 0
    let minK = Math.ceil(-gridOffset / stepDuration);
    
    ctx.strokeStyle = 'rgba(255, 255, 255, 0.35)';
    ctx.lineWidth = 1;
    
    let k = minK;
    while (true) {
      const timeSec = gridOffset + k * stepDuration;
      const pct = timeSec / totalDuration;
      if (pct > 1.0) break;
      
      if (pct >= viewStart && pct <= viewEnd) {
        const x = Math.floor(((pct - viewStart) / (viewEnd - viewStart)) * canvas.width) + 0.5;
        ctx.beginPath();
        ctx.moveTo(x, 0);
        ctx.lineTo(x, canvas.height);
        ctx.stroke();
      }
      k++;
    }
  }
}

// Virtual Keyboard mouse / drag triggers
let isMouseDown = false;

function setupKeyboardMouseEvents() {
  document.addEventListener('mousedown', () => {
    isMouseDown = true;
  });
  document.addEventListener('mouseup', () => {
    isMouseDown = false;
    sampler.stopAll();
    // clear all pressed highlights
    document.querySelectorAll('.key').forEach(el => {
      el.classList.remove('pressed', 'pressed-mouse', 'pressed-computer', 'pressed-midi');
    });
  });

  const keys = document.querySelectorAll('.key');
  keys.forEach(key => {
    const offset = parseInt(key.dataset.noteOffset);
    
    key.addEventListener('mousedown', (e) => {
      e.stopPropagation();
      isMouseDown = true;
      if (!key.classList.contains('pressed')) {
        const note = (octave * 12) + offset;
        sampler.playNote(note);
        key.classList.add('pressed', 'pressed-mouse');
      }
    });
    
    key.addEventListener('mouseenter', () => {
      if (isMouseDown && !key.classList.contains('pressed')) {
        const note = (octave * 12) + offset;
        sampler.playNote(note);
        key.classList.add('pressed', 'pressed-mouse');
      }
    });
    
    key.addEventListener('mouseleave', () => {
      const note = (octave * 12) + offset;
      sampler.stopNote(note);
      key.classList.remove('pressed', 'pressed-mouse');
    });
  });
}

// Computer Keyboard Map
const KEY_MAP = {
  'KeyA': 0,
  'KeyW': 1,
  'KeyS': 2,
  'KeyE': 3,
  'KeyD': 4,
  'KeyF': 5,
  'KeyT': 6,
  'KeyG': 7,
  'KeyY': 8,
  'KeyH': 9,
  'KeyU': 10,
  'KeyJ': 11,
  'KeyK': 12,
  'KeyO': 13,
  'KeyL': 14,
  'KeyP': 15,
  'Semicolon': 16
};

window.addEventListener('keydown', (e) => {
  if (e.repeat) return;
  if (e.target.tagName === 'INPUT' || e.target.tagName === 'SELECT') return;
  
  const offset = KEY_MAP[e.code];
  if (offset !== undefined) {
    const note = (octave * 12) + offset;
    keysPressed.set(e.code, note);
    sampler.playNote(note);
    highlightKey(note, true, 'computer');
  }
});

window.addEventListener('keyup', (e) => {
  if (e.target.tagName === 'INPUT' || e.target.tagName === 'SELECT') return;
  
  const note = keysPressed.get(e.code);
  if (note !== undefined) {
    sampler.stopNote(note);
    highlightKey(note, false, 'computer');
    keysPressed.delete(e.code);
  }
});

// MIDI Integration
function setupMIDI() {
  const led = document.getElementById('midi-led');
  const statusEl = document.getElementById('midi-status');
  
  if (navigator.requestMIDIAccess) {
    navigator.requestMIDIAccess()
      .then(onMIDISuccess, () => {
        if (led) led.className = 'led led-red';
        if (statusEl) statusEl.textContent = 'Denied';
      });
  } else {
    if (led) led.className = 'led led-grey';
    if (statusEl) statusEl.textContent = 'Not supported';
  }
}

function onMIDISuccess(midiAccess) {
  updateMIDIDevices(midiAccess);
  midiAccess.onstatechange = () => {
    updateMIDIDevices(midiAccess);
  };
}

function updateMIDIDevices(midiAccess) {
  const inputs = Array.from(midiAccess.inputs.values());
  const led = document.getElementById('midi-led');
  const statusEl = document.getElementById('midi-status');
  
  if (!led || !statusEl) return;
  
  if (inputs.length > 0) {
    led.className = 'led led-green';
    statusEl.textContent = inputs.map(i => i.name).join(', ');
    
    inputs.forEach(input => {
      input.onmidimessage = onMIDIMessage;
    });
  } else {
    led.className = 'led led-grey';
    statusEl.textContent = 'No devices';
  }
}

function onMIDIMessage(event) {
  const [status, note, velocity] = event.data;
  const cmd = status & 0xF0;
  
  // Note On
  if (cmd === 0x90 && velocity > 0) {
    sampler.playNote(note);
    highlightKey(note, true, 'midi');
  } 
  // Note Off
  else if (cmd === 0x80 || (cmd === 0x90 && velocity === 0)) {
    sampler.stopNote(note);
    highlightKey(note, false, 'midi');
  }
}

// Highlight virtual keyboard keys
function highlightKey(note, isPressed, type = 'mouse') {
  const startMidiNote = octave * 12;
  const offset = note - startMidiNote;
  if (offset >= 0 && offset <= 24) {
    const el = document.querySelector(`.key[data-note-offset="${offset}"]`);
    if (el) {
      if (isPressed) {
        el.classList.add('pressed');
        el.classList.add(`pressed-${type}`);
      } else {
        el.classList.remove('pressed', 'pressed-mouse', 'pressed-computer', 'pressed-midi');
      }
    }
  }
}

// Octave display updater
function updateOctaveDisplay() {
  const rangeDisplay = document.getElementById('octave-range-display');
  if (rangeDisplay) {
    const noteNames = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    const startNote = noteNames[0] + octave;
    const endNote = noteNames[0] + (octave + 2);
    rangeDisplay.textContent = `${startNote} - ${endNote}`;
  }
}
