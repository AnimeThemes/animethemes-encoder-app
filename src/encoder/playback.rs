use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use gpui_kit::RenderImage;
use image::{Frame, RgbaImage};
use rodio::{OutputStream, OutputStreamBuilder, Sink};

use super::Tools;
use super::preview::{PreviewFrame, PreviewSize, finish_preroll, preview_graph, seek_filters, seek_input};
use super::tools::command;
use crate::model::{AudioRegion, Source, audio_gain};

const FPS: f64 = 30.0;
const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: u16 = 2;

/// Effects in the preview.
#[derive(Clone, Default)]
pub struct PreviewEffects {
    pub regions: Vec<AudioRegion>,
    /// FFmpeg audio filters of the sequence.
    pub audio: String,
    /// Source time at which the audio filter clock is zero.
    pub audio_origin: f64,
    /// Timed video filters based on the playback clock.
    pub video: String,
    pub video_history_start: Option<f64>,
    pub compare: bool,
    pub size: PreviewSize,
}

type Regions = Arc<Mutex<Arc<[AudioRegion]>>>;

pub enum PlaybackEvent {
    Frame(f64, PreviewFrame),
    Warning(String),
    Finished(Result<()>),
}

pub struct Playback {
    pub events: Receiver<PlaybackEvent>,
    stopped: Arc<AtomicBool>,
    volume: Arc<AtomicU32>,
    regions: Regions,
}

impl Playback {
    pub fn start(tools: Tools, source: Source, start: f64, volume: f32, mut effects: PreviewEffects) -> Self {
        let (sender, events) = mpsc::sync_channel(3);
        let stopped = Arc::new(AtomicBool::new(false));
        let gain = Arc::new(AtomicU32::new(volume.to_bits()));
        let worker_stop = stopped.clone();
        let worker_gain = gain.clone();
        let regions: Regions = Arc::new(Mutex::new(std::mem::take(&mut effects.regions).into()));
        let worker_regions = regions.clone();
        thread::spawn(move || {
            let result = play(
                &tools,
                &source,
                start,
                &worker_stop,
                &worker_gain,
                &worker_regions,
                &effects,
                &sender,
            );
            let _ = sender.send(PlaybackEvent::Finished(result));
        });
        Self {
            events,
            stopped,
            volume: gain,
            regions,
        }
    }

    /// Changes the audio regions heard in the preview without restarting it.
    pub fn set_regions(&self, regions: Vec<AudioRegion>) {
        *self.regions.lock().unwrap() = regions.into();
    }

    pub fn set_volume(&self, gain: f32) {
        self.volume.store(gain.clamp(0., 1.).to_bits(), Ordering::Relaxed);
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
    }
}

pub(super) struct Decoder {
    pub child: Child,
    pub stdout: BufReader<ChildStdout>,
}

impl Decoder {
    pub fn spawn(mut command: Command) -> Result<Self> {
        let mut child = command.stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let stdout = BufReader::with_capacity(64 * 1024, child.stdout.take().unwrap());
        Ok(Self { child, stdout })
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(super) fn input(tools: &Tools, source: &Source, start: f64) -> Command {
    let mut process = command(&tools.ffmpeg);
    process.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-threads", "2"]);
    seek_input(&mut process, source, start);
    process
}

struct Pcm {
    decoder: Decoder,
    stopped: Arc<AtomicBool>,
    start: f64,
    sample: u64,
    shared_regions: Regions,
    regions: Arc<[AudioRegion]>,
    gain: f32,
}

/// Audio frames between checks for changed regions, 10 ms.
const REGION_REFRESH: u64 = SAMPLE_RATE as u64 / 100;

/// Runs filters written for the sequence clock on audio that starts elsewhere.
/// `offset` is the filter time of the first decoded sample.
fn audio_filter(filters: &str, offset: f64) -> String {
    if filters.is_empty() {
        return String::new();
    }
    format!("aresample=ochl=stereo,asetpts=PTS+({offset:.6})/TB,{filters},asetpts=PTS-({offset:.6})/TB")
}

impl Pcm {
    fn open(
        tools: &Tools,
        source: &Source,
        start: f64,
        stopped: Arc<AtomicBool>,
        shared_regions: Regions,
        filter: &str,
    ) -> Result<Self> {
        let mut command = input(tools, source, start);
        command.args(["-map", &format!("0:{}", source.audio), "-vn"]);
        let graph = seek_filters(source, start, true, filter);
        if !graph.is_empty() {
            command.args(["-af", &graph]);
        }
        command.args(["-ac", "2", "-ar", "48000", "-f", "f32le", "pipe:1"]);
        let mut decoder = Decoder::spawn(command)?;
        // Prime the decoder before the playback clock starts, especially after seeking.
        ensure!(
            !decoder.stdout.fill_buf()?.is_empty(),
            if filter.is_empty() {
                "No audio available at this position."
            } else {
                "No audio available at this position. Check the sequence's audio filters."
            }
        );
        let regions = shared_regions.lock().unwrap().clone();
        Ok(Self {
            decoder,
            stopped,
            start,
            sample: 0,
            shared_regions,
            regions,
            gain: 1.,
        })
    }
}

impl Iterator for Pcm {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.stopped.load(Ordering::Relaxed) {
            return None;
        }
        let mut bytes = [0; 4];
        self.decoder.stdout.read_exact(&mut bytes).ok()?;
        if self.sample % CHANNELS as u64 == 0 {
            let frame = self.sample / CHANNELS as u64;
            if frame % REGION_REFRESH == 0 {
                self.regions = self.shared_regions.lock().unwrap().clone();
            }
            let time = self.start + frame as f64 / SAMPLE_RATE as f64;
            self.gain = audio_gain(&self.regions, time) as f32;
        }
        self.sample += 1;
        Some(f32::from_le_bytes(bytes) * self.gain)
    }
}

impl rodio::Source for Pcm {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        CHANNELS
    }
    fn sample_rate(&self) -> u32 {
        SAMPLE_RATE
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

struct Audio {
    sink: Sink,
    _stream: OutputStream,
}

impl Audio {
    fn open(
        tools: &Tools,
        source: &Source,
        start: f64,
        stopped: Arc<AtomicBool>,
        regions: Regions,
        filter: &str,
    ) -> Result<Self> {
        let stream = OutputStreamBuilder::open_default_stream().context("Could not open audio output.")?;
        let pcm = Pcm::open(tools, source, start, stopped, regions, filter)?;
        let sink = Sink::connect_new(stream.mixer());
        sink.pause();
        sink.append(pcm);
        Ok(Self { sink, _stream: stream })
    }
}

fn play(
    tools: &Tools,
    source: &Source,
    start: f64,
    stopped: &Arc<AtomicBool>,
    volume: &AtomicU32,
    regions: &Regions,
    effects: &PreviewEffects,
    sender: &SyncSender<PlaybackEvent>,
) -> Result<()> {
    let video_start = effects.video_history_start.unwrap_or(start);
    let mut command = input(tools, source, video_start);
    let paired = effects.compare && !effects.video.is_empty();
    let fit = effects.size.fit(true);
    let graph = if video_start < start {
        let graph = preview_graph(&effects.video, &fit, paired);
        format!("{},fps={FPS}", finish_preroll(source, &graph, video_start, start))
    } else {
        preview_graph(&effects.video, &format!("fps={FPS},{fit}"), paired)
    };
    let graph = seek_filters(source, video_start, false, &graph);
    command.args([
        "-map",
        &format!("0:{}", source.video),
        "-an",
        "-filter_threads",
        "2",
        "-vf",
        &graph,
        "-pix_fmt",
        "bgra",
        "-threads:v",
        "1",
        "-f",
        "rawvideo",
        "pipe:1",
    ]);
    let mut video = Decoder::spawn(command)?;
    let audio_filter = audio_filter(&effects.audio, start - effects.audio_origin);
    let audio = match Audio::open(tools, source, start, stopped.clone(), regions.clone(), &audio_filter) {
        Ok(audio) => Some(audio),
        Err(error) => {
            let _ = sender.send(PlaybackEvent::Warning(error.to_string()));
            None
        }
    };
    let mut clock = None;
    let mut index = 0u64;
    let width = effects.size.width * if paired { 2 } else { 1 };
    let height = effects.size.height;
    while !stopped.load(Ordering::Relaxed) {
        let mut pixels = vec![0; (width * height * 4) as usize];
        match video.stdout.read_exact(&mut pixels) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => break,
            Err(error) => return Err(error.into()),
        }

        let clock = *clock.get_or_insert_with(|| {
            if let Some(audio) = &audio {
                audio.sink.set_volume(f32::from_bits(volume.load(Ordering::Relaxed)));
                audio.sink.play();
            }
            Instant::now()
        });
        let offset = index as f64 / FPS;
        let deadline = clock + Duration::from_secs_f64(offset);
        while Instant::now() < deadline {
            if stopped.load(Ordering::Relaxed) {
                return Ok(());
            }
            if let Some(audio) = &audio {
                audio.sink.set_volume(f32::from_bits(volume.load(Ordering::Relaxed)));
            }
            thread::sleep(
                deadline
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(5)),
            );
        }

        let image = RgbaImage::from_raw(width, height, pixels).unwrap();
        let frame = Arc::new(RenderImage::new(smallvec::smallvec![Frame::new(image)]));
        let picture = PreviewFrame { image: frame, paired };
        if let Err(TrySendError::Disconnected(_)) = sender.try_send(PlaybackEvent::Frame(start + offset, picture)) {
            return Ok(());
        }
        index += 1;
    }
    if !stopped.load(Ordering::Relaxed) {
        ensure!(video.child.wait()?.success(), "Video playback decoder failed.");
        if let Some(clock) = clock {
            let end = clock + Duration::from_secs_f64(index as f64 / FPS);
            while Instant::now() < end && !stopped.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(5));
            }
        }
    }
    if let Some(audio) = &audio {
        audio.sink.stop();
    }
    ensure!(
        index > 0 || stopped.load(Ordering::Relaxed),
        "Could not decode video for playback."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AudioEffect;

    #[test]
    #[ignore = "requires FFmpeg and FFprobe"]
    fn preview_plays_regions_and_sequence_filters() -> Result<()> {
        let tools = crate::encoder::tests::test_tools();
        let temp = tempfile::tempdir()?;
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

            // The sequence starts at 2 s and playback in the middle of it, at 3 s.
            let origin = if source.seeks_output() { 0. } else { 2. };
            let mute =
                |from: f64, to: f64| format!("volume=enable='between(t,{},{})':volume=0", from - origin, to - origin);
            let peaks = |filters: &str| -> Result<Vec<f32>> {
                let regions: Regions = Arc::new(Mutex::new(
                    vec![AudioRegion {
                        effect: AudioEffect::Mute,
                        start: 4.,
                        end: 4.5,
                    }]
                    .into(),
                ));
                let samples = Pcm::open(
                    &tools,
                    &source,
                    3.,
                    Arc::new(AtomicBool::new(false)),
                    regions,
                    &audio_filter(filters, 3. - origin),
                )?
                .take(96_000 * 3)
                .collect::<Vec<_>>();
                // One peak for each 100 ms.
                Ok(samples
                    .chunks(9_600)
                    .map(|part| part.iter().fold(0f32, |peak, s| peak.max(s.abs())))
                    .collect())
            };

            let original = peaks("")?;
            let filtered = peaks(&mute(5., 5.5))?;
            assert_eq!(filtered.len(), 30, "{name}");
            for index in 0..30 {
                let time = 3. + index as f64 * 0.1 + 0.05;
                let region = (4. ..4.5).contains(&time);
                let filter = (5. ..5.5).contains(&time);
                // Filters change whole audio frames, so skip their boundaries.
                if [20, 24, 25].contains(&index) {
                    continue;
                }
                assert_eq!(original[index] < 0.001, region, "{name} at {time:.2}");
                assert_eq!(filtered[index] < 0.001, region || filter, "{name} at {time:.2}");
            }
        }
        Ok(())
    }
}
