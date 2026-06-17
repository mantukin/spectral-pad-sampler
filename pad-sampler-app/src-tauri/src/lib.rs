mod commands;
mod dsp;
mod sampler;

use std::sync::Mutex;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Spawn a background thread to initialize and keep the rodio OutputStream alive
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        match rodio::OutputStream::try_default() {
            Ok((_stream, handle)) => {
                tx.send(Ok(handle)).unwrap();
                // Sleep this thread forever to keep the RAII stream object alive
                loop {
                    std::thread::park();
                }
            }
            Err(e) => {
                let err_msg = format!("Failed to open default audio output device: {}", e);
                eprintln!("{}", err_msg);
                tx.send(Err(err_msg)).unwrap();
            }
        }
    });

    let stream_handle = match rx.recv() {
        Ok(Ok(handle)) => Some(handle),
        _ => None,
    };

    let sampler_state = Mutex::new(commands::SamplerState::new(stream_handle));

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(sampler_state)
        .invoke_handler(tauri::generate_handler![
            commands::process_audio_file,
            commands::export_wav_file,
            commands::play_note,
            commands::stop_note,
            commands::release_all_notes,
            commands::panic_sampler,
            commands::update_sampler_adsr,
            commands::update_sampler_volume,
            commands::update_sampler_root_note,
            commands::update_sampler_loop,
            commands::update_sampler_granular_mode,
            commands::update_sampler_granular_buffer_size,
            commands::update_sampler_granular_speed,
            commands::update_sampler_loop_fade,
            commands::update_sampler_lpf_cutoff,
            commands::update_sampler_hpf_cutoff,
            commands::update_sampler_filter_env,
            commands::get_active_voice_count,
            commands::update_sampler_range,
            commands::get_sampler_playheads,
            commands::load_raw_audio_file,
            commands::update_sampler_reverse,
            commands::update_sampler_mono
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
