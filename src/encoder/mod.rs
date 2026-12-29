mod preview;
pub(crate) use pipeline::join_filter as join_preview_filters;
pub use preview::{PreviewFrame, PreviewSize, frame, frame_times, thumbnail};
mod playback;
pub use playback::{Playback, PlaybackEvent, PreviewEffects};
mod arguments;
mod control;
mod export;
mod ffmpeg_install;
mod import;
mod pipeline;
mod process;
mod suspension;
mod tools;
mod validation;
mod waveform;

#[cfg(test)]
mod tests;

pub use control::Control;
#[cfg(test)]
pub use export::export_commands;
pub use export::{
    clear_output_commands, export_outputs, output_command_path, prepare_commands, write_initial_commands,
};
pub use ffmpeg_install::{PreparedFfmpeg, download_ffmpeg, download_supported, recommended_version};
pub use import::import_commands;
pub use pipeline::launch;
pub use process::{Event, Progress};
pub use tools::{ToolVersion, Tools};
pub use validation::validate;
pub use waveform::{Waveform, waveform};
