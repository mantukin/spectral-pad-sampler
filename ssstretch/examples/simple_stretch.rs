use ssstretch::Stretch;

fn test_latency(speed: f64, pitch_semitones: f32) {
    let sample_rate = 48000.0;
    let mut stretch = Stretch::new();
    stretch.preset_cheaper(1, sample_rate);
    stretch.set_transpose_semitones(pitch_semitones, None);

    let block = stretch.block_samples() as usize;
    let interval = stretch.interval_samples() as usize;
    let input_lat = stretch.input_latency() as f64;
    let output_lat = stretch.output_latency() as f64;
    
    let spike_idx = 10000;
    let total_samples = 30000;
    let mut input = vec![vec![0.0f32; total_samples]];
    input[0][spike_idx] = 1.0; // Impulse spike

    // Seek up to spike_idx
    let seek_samples = block + interval;
    let mut seek_input = vec![vec![0.0f32; seek_samples]];
    for i in 0..seek_samples {
        let idx = spike_idx.saturating_sub(seek_samples) + i;
        seek_input[0][i] = input[0][idx];
    }
    stretch.seek_vec(&seek_input, seek_samples as i32, speed);

    // Process from spike_idx onwards
    let chunk_size = 256;
    let out_size = (chunk_size as f64 / speed) as usize;
    let num_blocks = 50;
    let mut output = vec![vec![0.0f32; out_size * num_blocks]];
    
    for block_idx in 0..num_blocks {
        let mut input_chunk = vec![vec![0.0f32; chunk_size]];
        for i in 0..chunk_size {
            let idx = spike_idx + block_idx * chunk_size + i;
            if idx < total_samples {
                input_chunk[0][i] = input[0][idx];
            }
        }
        
        let mut output_chunk = vec![vec![0.0f32; out_size]];
        stretch.process_vec(&input_chunk, chunk_size as i32, &mut output_chunk, out_size as i32);
        
        let start_out = block_idx * out_size;
        for i in 0..out_size {
            output[0][start_out + i] = output_chunk[0][i];
        }
    }

    // Find the index of the MAXIMUM absolute value
    let mut max_idx = 0;
    let mut max_val = 0.0f32;
    for i in 0..output[0].len() {
        let val = output[0][i].abs();
        if val > max_val {
            max_val = val;
            max_idx = i;
        }
    }

    let formula_val = output_lat + input_lat / speed;
    println!("--- Test (speed={}, pitch={}) ---", speed, pitch_semitones);
    println!("Formula (output_lat + input_lat/speed): {:.2}", formula_val);
    println!("Max peak detected at output index: {}", max_idx);
    println!("Difference (Max peak - Formula): {}", max_idx as f64 - formula_val);
    println!("Max value: {}", max_val);
    if max_idx > 3 && max_idx + 3 < output[0].len() {
        println!("Values around peak: {:?}", &output[0][max_idx.saturating_sub(3)..=max_idx + 3]);
    }
}

fn main() {
    test_latency(1.0, 0.0);
    test_latency(1.0, 12.0); // Pitch shift up
    test_latency(1.5, 0.0);  // Speed up
    test_latency(0.75, 0.0); // Slow down
    test_latency(2.0, -5.0); // Combined speed/pitch
}