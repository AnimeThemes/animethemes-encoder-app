# AnimeThemes Encoder

A native Rust desktop application built with [GPUI Kit](https://gpui-kit.com/) for encoding videos to [AnimeThemes](https://animethemes.moe/) WebM standards.

Based on the workflows in the [AnimeThemes Batch Encoder](https://github.com/AnimeThemes/animethemes-batch-encoder-ts).

> [!WARNING]
> This tool is AI generated to support complex features and speed up a non-critical workflow. If you prefer not to use it, a [hand-written CLI tool](https://github.com/AnimeThemes/animethemes-batch-encoder-ts) is available with fewer features.

## Download and run

Download the Windows x64 ZIP from the release page, extract the entire archive, then open `animethemes-encoder.exe`.

Use **Download FFmpeg** in the sidebar to install the recommended FFmpeg and FFprobe in `ffmpeg/bin` next to the executable. Extract the app to a folder you can write to. The download is verified against the SHA-256 checksum in `ffmpeg.json`. If you already have FFmpeg and FFprobe on PATH, you can use those. The sidebar offers **Update FFmpeg** when the detected version differs from the recommended version.

To upgrade from a version that bundled FFmpeg, extract this ZIP over the app files once. The existing `ffmpeg` directory can stay in place. Subsequent app updates preserve your FFmpeg installation.

## Workflow

- Select one or more source videos, choose the video and audio streams from dropdowns, set sequence boundaries, and configure the output directory.
- Generate batches of two-pass VP9 encodes using VBR, CBR and CQ, with multiple CRFs, bitrates, and video filters with editable filename suffixes.
- Choose **Add as available**, **Add to queue**, or **Encode now**. Add more batches while a queue is running.
- Import existing command files from the TypeScript batch encoder as available native jobs.
- Configure independent sequence cards with VP9, Video filters, and Audio filters tabs, repeatable CRF and bitrate values, and editable filter graphs.
- Edit pending or interrupted jobs, including imported TXT jobs, and export updated FFmpeg command pairs, with a separate TXT file per WebM output.
- Suspend and resume individual FFmpeg encodes. Paused jobs retain their parallel slot.
- Set the number of concurrent encodes, pause scheduling, reorder queued jobs, stop individual encodes, retry failures, and inspect progress or errors.
- Use **New preset** to create reusable settings. Choose a **Default preset** for new videos and reuse it across sessions. The read-only built-in presets are **Standard** (original batch settings), **Seasonal** (VBR CRF 15, nuked 720p and 720p), and **BD** (VBR CRF 15, nuked and original). All use four threads.
- Check completed WebMs for AnimeThemes video, audio, metadata, file size, and loudness requirements.

## Video editor and notifications

**Source videos** shows the end of the selected video stream and the container duration. Leaving **End** blank uses the end of the video stream. An imported TXT with an out-of-range end can be edited before it is queued or exported.

Selecting a source video opens it in the video editor. Use the **Video editor** button of a source to open it again, or of a queued or imported encode while editing it. Open the video editor to play or pause the selected video and audio streams, seek through the source, and adjust preview volume. Edit the playback position, start, or end directly and press Enter or click elsewhere, or step each value by individual frames. Seeking keeps playback running when it was playing. The sequence list allows renaming, editing, adding, and deleting sequences for the current source. Switching to another sequence saves the current range. Sequence times are displayed as `MM:SS.mmm`, with exact frame boundaries retained internally.

A single slider holds the start, position, and end. The **Pointer** button chooses whether the position can leave the selected area; when it is locked, seeking and playback stay between the start and end.

Hover over the timeline to see thumbnails. Drag the playback pointer to scrub the main preview, which resumes playback on release if it was playing before the drag. Open **Keyboard shortcuts** to see the controls. Space or K plays or pauses, Left and Right seek five seconds, Up and Down change volume by five percentage points, and comma and period step one frame.

Drag the handle below the player to resize it. Press **F** or use the full-screen button to enter or leave full screen. **Escape** also exits full screen. Use the comparison button to see the source on the left and the filtered video on the right, then drag the divider to reveal either side. The right side always includes the selected sequence's regional filters. The dropdown adds the selected output's global filter. Choose **Original** in the dropdown to preview the regional filters alone.

The audio waveform shows the selected area by default and can be zoomed. Drag over it to select a part and apply **Fade in**, **Fade out**, or **Mute**, then drag the part or its edges, or enter its times, to adjust it. Outside each part the volume is unchanged. Hold **Ctrl** while scrolling over the waveform to zoom. Drag with the middle mouse button to pan. The effects are added to the sequence's audio filters when it is encoded or exported.

To apply a Standard video filter to part of a sequence, drag across the **Video** filmstrip or enter the selection timestamps. Select a saved filter to edit its timestamps, change it, or remove it. **Original** in the filmstrip controls clears regional filters from the selection. The **Video Filters** tab defines the global filters. Each global filter variant creates a separate output per encoding configuration. Every output of a sequence carries all its regional filters, which remain editable when its exported TXT is imported. Regional 720p effects process the selected frames at 720p while the output keeps its configured resolution.

Use **Effects** to toggle the preview's video and audio effects. The split comparison always shows video effects on the filtered side. Loudness normalization is only applied when encoding. Use **View** on a completed encode in the queue to watch the result, with its waveform, in the application.

Notifications are individually opt-in for started, completed, and failed encodes. The sidebar checks the latest GitHub release and verifies the portable ZIP before applying an app update. Release builds use the repository provided by GitHub Actions, with AnimeThemes/animethemes-encoder-app as the local-build default.

Each generated output receives its own `.txt` command file with the same filename stem as its WebM. These are created with the job and refreshed with measured audio normalization during encoding or export. **Clear TXT** renames the file to the base output name and removes directory paths and encoding suffixes from its commands. **Clear WebM** removes the same suffixes from the filename of a completed WebM. If the destination already exists, the files are left intact. Cleared commands use relative paths, so place the source video in the working directory when running them manually.

## Development

Install Rust and the native build tools needed by GPUI for your platform. For Windows development, install Visual Studio Build Tools with the C++ desktop workload. Linux builds also require the ALSA development library for audio playback.

```powershell
cargo run
```

The app prefers its local `ffmpeg/bin` directory. Debug builds also look in `.ffmpeg-cache`, which can be populated with:

```powershell
./scripts/fetch-ffmpeg.ps1
```

Without it, the application uses FFmpeg and FFprobe from PATH. The sidebar shows a warning when the version differs from the pinned one.

## Package for Windows

From the project root:

```powershell
./scripts/package-windows.ps1
```

The script creates `dist/AnimeThemes-Encoder-windows-x64.zip` with the release executable, license, and README in an `AnimeThemes-Encoder` folder. The Windows updater renames legacy versioned folders when that name is available. The in-app Windows x64 download uses the pinned build from the [Gyan.dev releases](https://github.com/GyanD/codexffmpeg/releases) and installs its license and build details with the tools. To change the recommended FFmpeg build, update the version, URL, and checksum in `ffmpeg.json` and release a new application version.

## Project structure

- `src/ui/` contains the GPUI views, form state, and AnimeThemes dark palette.
- `src/model/` contains media information, encode combinations, presets, and preset persistence.
- `src/encoder/` contains FFmpeg arguments, process management, the encoding pipeline, and validation.
- `src/queue.rs` manages the job scheduler and cancellation.
- `scripts/` contains release packaging.

The AnimeThemes [web client's color tokens](https://github.com/AnimeThemes/animethemes-web/tree/main/src/theme/colors) are used for the native interface.
The [official AnimeThemes SVG](https://github.com/AnimeThemes/animethemes-web/blob/main/public/img/logo.svg) is embedded in the UI, and a Windows icon is derived from the same artwork.

## Tests

```powershell
cargo test
cargo test queue_runs_new_jobs_and_stops_active_jobs -- --ignored
cargo test running_ffmpeg_can_pause_resume_and_stop -- --ignored
```

The ignored integration test generates a temporary video and verifies the real FFmpeg queue and output. It can use a bundled build by setting `ANIMETHEMES_TEST_FFMPEG_DIR` to the directory containing FFmpeg and FFprobe.
