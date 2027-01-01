use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Result, ensure};

use super::arguments::args;
use super::process::{NULL, run};
use super::tools::command;
use super::{Control, Event, Tools};
use crate::model::{self, Preset};
use crate::queue::{Queue, Status};

pub(super) fn test_tools() -> Tools {
    if let Some(dir) = std::env::var_os("ANIMETHEMES_TEST_FFMPEG_DIR") {
        let bin = PathBuf::from(dir);
        return Tools {
            ffmpeg: bin.join(format!("ffmpeg{}", std::env::consts::EXE_SUFFIX)),
            ffprobe: bin.join(format!("ffprobe{}", std::env::consts::EXE_SUFFIX)),
        };
    }
    Tools::discover()
}

#[test]
#[ignore = "requires FFmpeg and FFprobe"]
fn temporal_preview_matches_continuous_filtering() -> Result<()> {
    let tools = test_tools();
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("temporal.mkv");
    let status = command(&tools.ffmpeg)
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "nullsrc=s=160x90:r=24,geq=lum='100+4*sin(N+X+Y)':cb=128:cr=128",
        ])
        .args([
            "-f", "lavfi", "-i", "anullsrc", "-t", "2", "-c:v", "ffv1", "-c:a", "flac",
        ])
        .arg(&path)
        .status()?;
    ensure!(status.success(), "Could not create the temporal filter fixture.");
    let source = tools.source(path)?;
    let size = super::PreviewSize::default();
    let graph = "hqdn3d=0:0:3:3,gradfun,unsharp";
    let cold = super::frame(&tools, &source, 1., graph, false, size, None)?;
    let warmed = super::frame(&tools, &source, 1., graph, false, size, Some(0.))?;
    assert_ne!(cold.image.as_bytes(0), warmed.image.as_bytes(0));

    let fit = size.fit(false);
    let reference = command(&tools.ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(&source.path)
        .args([
            "-an",
            "-frames:v",
            "1",
            "-vf",
            &format!(r"{graph},{fit},select=eq(n\,24)"),
        ])
        .args(["-c:v", "png", "-threads:v", "1", "-f", "image2pipe", "pipe:1"])
        .output()?;
    ensure!(
        reference.status.success(),
        "{}",
        String::from_utf8_lossy(&reference.stderr)
    );
    let mut pixels = image::load_from_memory(&reference.stdout)?.to_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    assert!(warmed.image.as_bytes(0).unwrap() == pixels.as_raw());
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg and FFprobe"]
fn m2ts_preview_matches_the_first_encoded_frame() -> Result<()> {
    let tools = test_tools();
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("offset.m2ts");
    let status = command(&tools.ffmpeg)
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x90:rate=24000/1001",
        ])
        .args(["-itsoffset", "0.11", "-f", "lavfi", "-i", "anullsrc", "-t", "18"])
        .args(["-c:v", "libx264", "-g", "96", "-c:a", "ac3"])
        .arg(&path)
        .status()?;
    ensure!(status.success(), "Could not create the M2TS fixture.");
    let source = tools.source(path)?;
    assert!(source.media.start_time() > 0.);
    let size = super::PreviewSize::default();
    for start in [1.220, 4.100, 8.040, 12.002, 15.500] {
        let encode =
            model::expand_sequence(&source, temp.path(), "clip", start, start + 1., &Preset::default(), &[])?.remove(0);
        let preview = super::frame(&tools, &source, start, "", false, size, None)?;
        let output = command(&tools.ffmpeg)
            .args(["-v", "error"])
            .args(super::arguments::input_args(&encode))
            .args(["-map", "0:v:0", "-an", "-frames:v", "1", "-vf", &size.fit(false)])
            .args(["-c:v", "png", "-threads:v", "1", "-f", "image2pipe", "pipe:1"])
            .output()?;
        ensure!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let mut pixels = image::load_from_memory(&output.stdout)?.to_rgba8();
        for pixel in pixels.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        assert!(
            preview.image.as_bytes(0).unwrap() == pixels.as_raw(),
            "Different frame at {start}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg and FFprobe"]
fn rejects_ranges_past_the_selected_video_even_when_the_container_is_longer() -> Result<()> {
    let tools = test_tools();
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("short video.mkv");
    let status = command(&tools.ffmpeg)
        .args(["-v", "error", "-f", "lavfi", "-i", "color=s=160x90:r=24:d=2"])
        .args([
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=48000:cl=stereo",
            "-t",
            "4",
            "-c:v",
            "libx264",
            "-c:a",
            "flac",
        ])
        .arg(&path)
        .status()?;
    ensure!(status.success(), "Could not generate the video fixture.");
    let source = tools.source(path)?;
    let container_end = source.media.duration().unwrap();
    let video_end = source.video_end().unwrap();
    assert!((video_end - 2.).abs() < 0.01);
    assert!((container_end - 4.).abs() < 0.01);

    let preset = Preset::default();
    let invalid = model::expand_sequence(&source, temp.path(), "clip", 0., container_end, &preset, &[]);
    assert!(
        invalid
            .unwrap_err()
            .to_string()
            .contains("End 00:04.000 is past the end of video stream #0 (00:02.000)")
    );
    let mut encode = model::expand_sequence(&source, temp.path(), "clip", 0., video_end, &preset, &[])?.remove(0);
    let txt = super::output_command_path(&encode);
    encode.end = container_end;
    assert!(super::write_initial_commands(&encode).is_err());
    assert!(!txt.exists());

    let legacy = temp.path().join("legacy.txt");
    std::fs::write(
        &legacy,
        r#"ffmpeg -ss 0 -to 4 -i "short video.mkv" -c:v libvpx-vp9 -crf 18 -b:v 0 -pass 2 clip.webm"#,
    )?;
    let mut legacy_jobs = super::import_commands(&tools, &legacy)?;
    let mut queue = Queue::new(tools);
    queue.add(vec![legacy_jobs.remove(0)], false)?;
    let job = &queue.jobs[0];
    assert!(job.error.as_deref().unwrap().contains("past the end of video stream"));
    assert!(queue.enqueue(job.id).is_err());
    assert!(!temp.path().join("clip.txt").exists());
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg and FFprobe"]
fn queue_runs_new_jobs_and_stops_active_jobs() -> Result<()> {
    let tools = test_tools();
    let temp = tempfile::tempdir()?;
    let source_path = temp.path().join("source video.mkv");
    let status = command(&tools.ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=24",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=1000:sample_rate=48000",
            "-t",
            "4",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
        ])
        .arg(&source_path)
        .status()?;
    ensure!(status.success(), "Failed to generate fixture");
    let source = tools.source(source_path)?;
    let times = super::frame_times(&tools, &source)?;
    assert!(times.len() > 60);
    assert!(times.windows(2).all(|frames| frames[0] < frames[1]));
    let first_frame = super::frame(&tools, &source, times[0], "", false, Default::default(), None)?;
    let next_frame = super::frame(&tools, &source, times[1], "", false, Default::default(), None)?;
    assert_ne!(first_frame.image.as_bytes(0), next_frame.image.as_bytes(0));
    let thumbnail = super::thumbnail(&tools, &source, times[24])?;
    assert_eq!(thumbnail.as_bytes(0).unwrap().len(), 176 * 99 * 4);

    let playback = super::Playback::start(
        tools.clone(),
        source.clone(),
        1.0,
        0.0,
        super::PreviewEffects {
            video: "unsharp".into(),
            compare: true,
            size: super::PreviewSize::for_view(1920., 1080., true),
            ..Default::default()
        },
    );
    let mut frames = Vec::new();
    while frames.len() < 3 {
        match playback.events.recv_timeout(Duration::from_secs(10))? {
            super::PlaybackEvent::Frame(time, image) => frames.push((time, image)),
            super::PlaybackEvent::Warning(_) => {}
            super::PlaybackEvent::Finished(result) => {
                result?;
                anyhow::bail!("Playback finished before rendering three frames.");
            }
        }
    }
    assert_eq!(frames[0].0, 1.0);
    assert!(frames[0].1.paired);
    assert_eq!(i32::from(frames[0].1.image.size(0).width), 3840);
    assert_eq!(i32::from(frames[0].1.image.size(0).height), 1080);
    assert!(frames[2].0 > frames[0].0);
    assert_ne!(frames[0].1.image.as_bytes(0), frames[2].1.image.as_bytes(0));
    playback.set_volume(0.0);
    drop(playback);
    let preset = Preset {
        limit_size: false,
        threads: 2,
        modes: vec![model::Mode::Vbr],
        crfs: vec![18],
        filters: vec![model::video_filters().remove(0)],
        ..Preset::default()
    };
    let mut queue = Queue::new(tools.clone());
    queue.add(
        model::expand_sequence(&source, temp.path(), "interrupted", 0.0, 4.0, &preset, &[])?,
        true,
    )?;
    queue.paused = false;
    queue.tick();
    assert_eq!(queue.active(), 1);
    let id = queue.jobs[0].id;
    queue.add(
        model::expand_sequence(&source, temp.path(), "completed", 0.0, 2.0, &preset, &[])?,
        true,
    )?;
    queue.stop(id);
    let deadline = Instant::now() + Duration::from_secs(60);
    while queue.active() > 0 || queue.count(Status::Queued) > 0 {
        ensure!(Instant::now() < deadline, "Queue did not finish");
        thread::sleep(Duration::from_millis(100));
        queue.tick();
    }
    assert_eq!(queue.jobs[0].status, Status::Stopped);
    assert!(!queue.jobs[0].encode.output.exists());
    assert_eq!(queue.jobs[1].status, Status::Done, "{:?}", queue.jobs[1].error);
    let media = tools.probe(&queue.jobs[1].encode.output)?;
    assert_eq!(media.videos().next().unwrap().codec_name.as_deref(), Some("vp9"));
    assert_eq!(media.audios().next().unwrap().codec_name.as_deref(), Some("opus"));
    assert!((media.duration().unwrap() - 2.0).abs() < 0.2);
    for entry in std::fs::read_dir(temp.path())? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        ensure!(!name.starts_with('.'), "{name} was left behind");
    }

    // The suffix can be removed from the finished file, but never over another.
    let id = queue.jobs[1].id;
    let clear = temp.path().join("completed.webm");
    std::fs::write(&clear, "other")?;
    assert!(queue.clear_output_name(id).is_err());
    std::fs::remove_file(&clear)?;
    assert_eq!(queue.clear_output_name(id)?, clear);
    assert_eq!(queue.jobs[1].output(), clear);
    assert!(clear.is_file() && !queue.jobs[1].encode.output.exists());
    assert!(!queue.jobs[1].has_suffix());
    let original_txt = queue.jobs[1].encode.output.with_extension("txt");
    let before = std::fs::read_to_string(&original_txt)?;
    let cleared = queue.clear_commands(id)?;
    assert_eq!(cleared, temp.path().join("completed.txt"));
    assert!(!original_txt.exists());
    let after = std::fs::read_to_string(&cleared)?;
    let audio_filter = |text: &str| -> Result<String> {
        let args = super::import::tokenize(text.lines().last().unwrap())?;
        Ok(args.windows(2).find(|pair| pair[0] == "-af").unwrap()[1].clone())
    };
    assert_eq!(audio_filter(&before)?, audio_filter(&after)?);
    assert_eq!(queue.clear_commands(id)?, cleared);

    let alternatives = Preset {
        modes: vec![model::Mode::Cbr, model::Mode::Cq],
        bitrates: vec![400],
        max_bitrates: vec![600],
        filters: vec![model::VideoFilter {
            name: "160p".into(),
            graph: "scale=-1:160".into(),
        }],
        audio_filter: "afade=d=0.2:curve=exp,volume=enable='between(t,0.2,0.4)':volume=0".into(),
        ..preset.clone()
    };
    queue.parallel = 2;
    queue.add(
        model::expand_sequence(&source, temp.path(), "alternatives", 2.0, 4.0, &alternatives, &[])?,
        true,
    )?;
    let first_alternative = queue.jobs[2].id;
    let former_path = queue.jobs[2].encode.output.with_extension("txt");
    let clean_path = queue.clear_commands(first_alternative)?;
    assert_eq!(clean_path, temp.path().join("alternatives.txt"));
    assert!(!former_path.exists());
    queue.tick();
    assert_eq!(queue.active(), 2);
    let deadline = Instant::now() + Duration::from_secs(60);
    while queue.active() > 0 {
        ensure!(Instant::now() < deadline, "Parallel queue did not finish");
        thread::sleep(Duration::from_millis(100));
        queue.tick();
    }

    for job in &queue.jobs[2..] {
        assert_eq!(job.status, Status::Done, "{:?}", job.error);
        let result = tools.probe(&job.encode.output)?;
        assert_eq!(result.videos().next().unwrap().height, Some(160));
        let command_file = super::output_command_path(&job.encode);
        assert!(command_file.is_file());
        assert!(!job.encode.output.with_extension("webm.txt").exists());
        assert_eq!(super::import_commands(&tools, &command_file)?.len(), 1);
    }

    let job = &queue.jobs[2];
    let clean = std::fs::read_to_string(&clean_path)?;
    assert!(!former_path.exists());
    for line in clean.lines() {
        let arguments = super::import::tokenize(line)?;
        assert!(
            arguments
                .windows(2)
                .any(|pair| pair[0] == "-i" && pair[1] == "source video.mkv")
        );
        assert!(
            arguments
                .windows(2)
                .any(|pair| pair[0] == "-passlogfile" && pair[1] == "alternatives")
        );
    }
    assert!(clean.contains("measured_I="));
    assert!(clean.lines().last().unwrap().ends_with("alternatives.webm"));
    assert!(job.encode.output.is_file());

    let completed_id = queue.jobs[3].id;
    let completed_path = queue.jobs[3].encode.output.with_extension("txt");
    let before = std::fs::read_to_string(&completed_path)?;
    assert!(!before.contains(".pass"));
    assert!(queue.clear_commands(completed_id).is_err());
    assert_eq!(std::fs::read_to_string(&completed_path)?, before);
    assert_eq!(std::fs::read_to_string(&clean_path)?, clean);

    // Importing a second-pass-only file must not destroy it when the output's
    // ordinary sidecar name would match the imported filename.
    let mut incomplete = queue.jobs[3].encode.clone();
    incomplete.output = temp.path().join("single.webm");
    incomplete.base_name = "single".into();
    incomplete.clean_commands = false;
    incomplete.renamed_commands = None;
    incomplete.command_file = Some(incomplete.output.with_extension("txt"));
    let original = incomplete.command_file.as_ref().unwrap();
    let second_pass = before.lines().last().unwrap();
    std::fs::write(original, second_pass)?;
    super::prepare_commands(&incomplete)?;
    assert_eq!(std::fs::read_to_string(original)?, second_pass);
    assert!(incomplete.output.with_extension("commands.txt").is_file());

    let command_file = temp.path().join("updated commands.txt");
    let edited: Vec<_> = queue.jobs[2..]
        .iter()
        .map(|job| {
            let mut encode = job.encode.clone();
            encode.clean_commands = false;
            encode
        })
        .collect();
    super::export_commands(&tools, &edited, &command_file)?;
    let imported = super::import_commands(&tools, &command_file)?;
    assert_eq!(imported.len(), edited.len());
    for (actual, expected) in imported.iter().zip(&edited) {
        assert_eq!(actual.mode, expected.mode);
        assert_eq!(actual.crf, expected.crf);
        assert_eq!(actual.bitrate, expected.bitrate);
        assert_eq!(actual.filter.graph, expected.filter.graph);
        assert_eq!(actual.audio_filter, expected.audio_filter);
        assert!((actual.start - expected.start).abs() < 0.001);
        assert!((actual.end - expected.end).abs() < 0.001);
        assert_eq!(actual.source.video, expected.source.video);
        assert_eq!(actual.source.audio, expected.source.audio);
        assert_eq!(actual.command_file.as_ref(), Some(&command_file));
        assert_eq!(actual.base_name, expected.base_name);
    }

    // -to counts from the start of the sequence when it follows the input.
    let relative = temp.path().join("relative.txt");
    std::fs::write(
        &relative,
        r#"ffmpeg -ss 1 -i "source video.mkv" -to 2 -c:v libvpx-vp9 -crf 18 -b:v 0 -pass 2 relative.webm
ffmpeg -ss 1 -to 2 -i "source video.mkv" -c:v libvpx-vp9 -crf 18 -b:v 0 -pass 2 absolute.webm"#,
    )?;
    let ranges: Vec<_> = super::import_commands(&tools, &relative)?
        .iter()
        .map(|job| (job.start, job.end))
        .collect();
    assert_eq!(ranges, [(1.0, 3.0), (1.0, 2.0)]);

    // Editing a job renames its generated TXT along with the output.
    let mut edit_queue = Queue::new(tools.clone());
    let job = |crf| {
        let preset = Preset {
            crfs: vec![crf],
            ..preset.clone()
        };
        model::expand_sequence(&source, temp.path(), "renamed", 0.0, 2.0, &preset, &[])
    };
    edit_queue.add(job(18)?, true)?;
    let id = edit_queue.jobs[0].id;
    let (_, previous) = edit_queue.begin_edit(id)?;
    edit_queue.finish_edit(id, job(24)?, previous)?;
    assert!(!temp.path().join("renamed-18.txt").exists());
    let commands = std::fs::read_to_string(temp.path().join("renamed-24.txt"))?;
    assert_eq!(commands.matches("-ss 00:00.000 -to 00:02.000 -i").count(), 2);

    let mut imported_queue = Queue::new(tools);
    imported_queue.add(imported, false)?;
    let id = imported_queue.jobs[0].id;
    let (mut edited, previous) = imported_queue.begin_edit(id)?;
    edited.mode = model::Mode::Vbr;
    edited.crf = 24;
    edited.bitrate = 0;
    edited.max_bitrate = 0;
    edited.output = temp.path().join("edited.webm");
    imported_queue.finish_edit(id, vec![edited], previous)?;
    assert_eq!(imported_queue.jobs[0].id, id);
    assert_eq!(imported_queue.jobs[0].encode.crf, 24);
    assert_eq!(imported_queue.jobs[0].status, Status::Available);
    assert_eq!(imported_queue.jobs[0].encode.command_file.as_ref(), Some(&command_file));

    Ok(())
}

#[test]
#[ignore = "requires FFmpeg and FFprobe"]
fn running_ffmpeg_can_pause_resume_and_stop() -> Result<()> {
    let tools = test_tools();
    let control = Arc::new(Control::default());
    let worker_control = control.clone();
    let (event_tx, event_rx) = mpsc::channel();
    let (progress_tx, progress_rx) = mpsc::channel();

    let worker = thread::spawn(move || {
        run(
            &tools,
            args(&[
                "-re",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=144x96:rate=24",
                "-t",
                "15",
                "-an",
                "-f",
                "null",
                NULL,
            ]),
            &worker_control,
            Some((1, &event_tx)),
            move |progress| {
                let _ = progress_tx.send(progress.seconds);
            },
        )
    });

    let result = (|| {
        let initial = progress_rx.recv_timeout(Duration::from_secs(12))?;
        control.request_pause(true);
        assert!(matches!(
            event_rx.recv_timeout(Duration::from_secs(5))?,
            Event::Paused(1, true)
        ));

        while progress_rx.try_recv().is_ok() {}
        thread::sleep(Duration::from_millis(750));
        assert!(
            progress_rx.try_recv().is_err(),
            "FFmpeg continued to encode while paused."
        );
        assert!(!worker.is_finished());

        control.request_pause(false);
        assert!(matches!(
            event_rx.recv_timeout(Duration::from_secs(5))?,
            Event::Paused(1, false)
        ));
        let resumed = progress_rx.recv_timeout(Duration::from_secs(5))?;
        assert!(resumed > initial);

        control.request_pause(true);
        assert!(matches!(
            event_rx.recv_timeout(Duration::from_secs(5))?,
            Event::Paused(1, true)
        ));
        Ok::<_, anyhow::Error>(())
    })();

    control.cancel();
    assert!(worker.join().expect("FFmpeg worker panicked").is_err());
    result
}

#[test]
#[ignore = "requires FFmpeg and FFprobe"]
fn audio_regions_change_only_their_part_of_the_output() -> Result<()> {
    use model::{AudioEffect, AudioRegion};

    let tools = test_tools();
    let temp = tempfile::tempdir()?;
    let region = |effect, start, end| AudioRegion { effect, start, end };
    let regions = [
        region(AudioEffect::FadeIn, 2.0, 2.5),
        region(AudioEffect::FadeOut, 3.0, 3.5),
        region(AudioEffect::Mute, 3.5, 4.0),
        region(AudioEffect::FadeIn, 4.0, 4.5),
        region(AudioEffect::FadeOut, 5.0, 6.0),
    ];
    let (start, end) = (2.0, 6.0);

    // M2TS uses output seeking, so its filters run on a different clock.
    for name in ["source.mkv", "source.m2ts"] {
        let path = temp.path().join(name);
        let status = command(&tools.ffmpeg)
            .args(["-loglevel", "error", "-f", "lavfi", "-i"])
            .arg("testsrc2=size=320x180:rate=24")
            .args(["-f", "lavfi", "-i", "sine=frequency=1000:sample_rate=48000"])
            .args(["-t", "8", "-c:v", "libx264", "-g", "24"])
            .args(["-pix_fmt", "yuv420p", "-ac", "2", "-c:a", "ac3"])
            .arg(&path)
            .status()?;
        ensure!(status.success(), "Failed to generate fixture");
        let source = tools.source(path)?;

        let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let waveform = super::waveform(&tools, &source, &stopped)?.unwrap();
        let full = waveform.peak(1.0, 7.0);
        assert!(full > 0.05, "{name}: {full}");
        stopped.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(super::waveform(&tools, &source, &stopped)?.is_none());

        let origin = if source.seeks_output() { 0.0 } else { start };
        let preset = Preset {
            audio_filter: model::audio_region_filters(&regions, start, end, origin).join(","),
            ..Preset::default()
        };
        let encode = model::expand_sequence(&source, temp.path(), "x", start, end, &preset, &[])?.remove(0);
        let output = temp.path().join("audio.wav");
        let mut arguments = super::arguments::input_args(&encode);
        arguments.extend(args(&["-map", "0:a:0", "-af"]));
        arguments.push(super::pipeline::audio_chain(&encode).into());
        arguments.push(output.as_os_str().to_owned());
        let status = command(&tools.ffmpeg)
            .args(["-y", "-loglevel", "error"])
            .args(arguments)
            .status()?;
        ensure!(status.success(), "Failed to apply audio regions");

        let samples = command(&tools.ffmpeg)
            .args(["-loglevel", "error", "-i"])
            .arg(&output)
            .args(["-ac", "2", "-ar", "48000", "-f", "f32le", "pipe:1"])
            .output()?
            .stdout
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]).abs())
            .collect::<Vec<_>>();
        assert!((samples.len() as f64 / 96000.0 - 4.0).abs() < 0.05);
        // Compare 10 ms peaks with the curve used by the preview and waveform.
        for (index, window) in samples.chunks(960).enumerate().take(398) {
            let time = start + index as f64 * 0.01;
            let near_jump = regions.iter().any(|r| (time - r.end).abs() < 0.021);
            if near_jump {
                continue;
            }
            let peak = window.iter().copied().fold(0.0, f32::max) / full;
            let expected = model::audio_gain(&regions, time + 0.005) as f32;
            assert!(
                (peak - expected).abs() < 0.16,
                "{name} at {time:.2}: {peak} instead of {expected}"
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg and FFprobe"]
fn video_regions_apply_to_the_selected_frames_and_round_trip_through_txt() -> Result<()> {
    let tools = test_tools();
    let temp = tempfile::tempdir()?;
    let region = model::VideoRegion {
        effect: model::VideoEffect::Grayscale,
        start: 2.,
        end: 3.,
    };
    let downscale = model::VideoRegion {
        effect: model::VideoEffect::Nuked720,
        start: 3.2,
        end: 3.8,
    };

    for name in ["source.mkv", "source.m2ts"] {
        let source_path = temp.path().join(name);
        let status = command(&tools.ffmpeg)
            .args(["-loglevel", "error", "-f", "lavfi", "-i", "color=red:s=128x72:r=10"])
            .args(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"])
            .args(["-t", "5", "-c:v", "libx264", "-g", "10", "-c:a", "ac3"])
            .arg(&source_path)
            .status()?;
        ensure!(status.success(), "Failed to generate {name}");

        let source = tools.source(source_path)?;
        let preset = Preset {
            modes: vec![model::Mode::Vbr],
            crfs: vec![18],
            filters: vec![
                model::VideoFilter {
                    name: "Original".into(),
                    graph: String::new(),
                },
                model::VideoFilter {
                    name: "unsharp".into(),
                    graph: "unsharp".into(),
                },
            ],
            ..Preset::default()
        };
        let encodes = model::expand_sequence(&source, temp.path(), name, 1., 4., &preset, &[region, downscale])?;
        assert_eq!(encodes.len(), 2);
        assert_ne!(encodes[0].output, encodes[1].output);
        for encode in &encodes {
            super::write_initial_commands(encode)?;
            let command_path = super::output_command_path(encode);
            let imported = super::import_commands(&tools, &command_path)?.remove(0);
            assert_eq!(imported.output, encode.output);
            assert_eq!(imported.filter.graph, encode.filter.graph);
            assert_eq!(imported.video_regions, [region, downscale]);
        }

        let effects = model::video_region_filters(
            &[model::VideoRegion {
                effect: model::VideoEffect::Grayscale,
                start: 0.,
                end: 1.,
            }],
            0.,
            1.,
            0.,
        );
        let comparison = super::frame(&tools, &source, 2.5, &effects, true, Default::default(), None)?;
        assert!(comparison.paired);
        assert_eq!(i32::from(comparison.image.size(0).width), 1920);
        let pixels = comparison.image.as_bytes(0).unwrap();
        let original = &pixels[100 * 4..100 * 4 + 3];
        let filtered = &pixels[(100 + 960) * 4..(100 + 960) * 4 + 3];
        assert!(original[2] > 200 && original[1] < 20 && original[0] < 20);
        assert_eq!(filtered, [filtered[0]; 3]);

        let effects = model::video_region_filters(
            &[model::VideoRegion {
                start: 0.,
                end: 1.,
                ..downscale
            }],
            0.,
            1.,
            0.,
        );
        let size = super::PreviewSize::for_view(1920., 1080., false);
        let enlarged = super::frame(&tools, &source, 3.5, &effects, true, size, None)?;
        assert!(enlarged.paired);
        assert_eq!(i32::from(enlarged.image.size(0).width), 3840);
        assert!(i32::from(enlarged.image.size(0).height) >= 1080);

        let original = &encodes[0];
        let arguments = super::arguments::video_args(original, 2, &original.output);
        let graph = &arguments.windows(2).find(|pair| pair[0] == "-vf").unwrap()[1];
        let output = command(&tools.ffmpeg)
            .args(["-loglevel", "error"])
            .args(super::arguments::input_args(original))
            .args(["-map", "0:v:0", "-vf"])
            .arg(graph)
            .args([
                "-an",
                "-pix_fmt",
                "rgb24",
                "-threads:v",
                "1",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .output()?;
        ensure!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let frames: Vec<_> = output.stdout.chunks_exact(128 * 72 * 3).collect();
        assert_eq!(frames.len(), 30, "{name}");
        for (index, frame) in frames.iter().enumerate() {
            let [red, green, blue] = [frame[0], frame[1], frame[2]];
            if (11..19).contains(&index) {
                assert_eq!([red, green, blue], [red; 3], "{name}, frame {index}");
            } else if index < 9 || index > 20 {
                assert!(red > 200 && green < 20 && blue < 20, "{name}, frame {index}");
            }
        }
    }
    Ok(())
}
