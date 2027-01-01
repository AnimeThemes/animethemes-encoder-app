use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::component::slider::{Slider, SliderEvent, SliderState, SliderValue};

use super::*;

mod filmstrip;
mod player;
mod sequences;
mod shortcuts;
mod still_preview;
mod thumbnails;
mod timeline;
mod video_effects;
mod waveform;

use waveform::Selection;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Timestamp {
    Cursor,
    Start,
    End,
}

impl Timestamp {
    const ALL: [Self; 3] = [Self::Cursor, Self::Start, Self::End];

    fn index(self) -> usize {
        self as usize
    }

    fn title(self) -> &'static str {
        match self {
            Self::Cursor => "Position",
            Self::Start => "Start",
            Self::End => "End",
        }
    }
}

#[derive(Clone, Copy)]
enum WaveDrag {
    Select,
    /// Moves the pointer when there is nothing to edit.
    Scrub,
    /// Region index and whether its start is dragged.
    Edge(usize, bool),
    /// Region index and distance from its start.
    Move(usize, f64),
}

#[derive(Clone, Copy)]
enum Drag {
    Timestamp(Timestamp),
    Wave {
        kind: WaveDrag,
        anchor: f64,
        moved: bool,
    },
    /// Last horizontal position while panning the waveform with the middle button.
    Pan(f32),
    Filmstrip {
        anchor: f64,
        moved: bool,
    },
    Comparison,
    PlayerResize {
        anchor: Pixels,
        height: f32,
    },
}

impl Drag {
    fn button(self) -> MouseButton {
        match self {
            Self::Pan(_) => MouseButton::Middle,
            _ => MouseButton::Left,
        }
    }
}

/// Stops the waveform decoder when the editor is closed.
struct StopOnDrop(Arc<AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Dragged times use the precision displayed in the timestamp fields.
fn milliseconds(time: f64) -> f64 {
    (time * 1000.).round() / 1000.
}

fn adjacent_frame(times: &[f64], position: f64, forward: bool) -> Option<f64> {
    let index = if forward {
        times.partition_point(|time| *time <= position + 0.0005)
    } else {
        times.partition_point(|time| *time < position - 0.0005).checked_sub(1)?
    };
    times.get(index).copied()
}

fn frame_at(times: &[f64], position: f64) -> Option<f64> {
    let next = times.partition_point(|time| *time <= position + 0.0005);
    next.checked_sub(1).map(|index| times[index])
}

/// Whether a job's source can still be opened in the video editor.
pub(super) fn available(source: &Source) -> bool {
    source.video_end().is_some() && source.path.is_file()
}

/// What the editor changes.
#[derive(Clone, Copy, PartialEq)]
enum Target {
    Sequence {
        source: usize,
        id: EntityId,
    },
    /// The queue job open on the edit page.
    Job,
    /// A finished encode, which can only be watched.
    Result,
}

pub(super) struct VideoEditor {
    focus: FocusHandle,
    source: Source,
    target: Target,
    start: f64,
    end: f64,
    cursor: f64,
    duration: f64,
    times: Vec<f64>,
    /// Keeps the pointer inside the selected area.
    locked: bool,
    /// Previews the effects and the sequence's audio filters.
    filtered: bool,
    drag: Option<Drag>,
    waveform: Option<Arc<encoder::Waveform>>,
    waveform_error: Option<String>,
    _waveform_stop: StopOnDrop,
    wave_view: Option<(f64, f64)>,
    regions: Vec<model::AudioRegion>,
    video_regions: Vec<model::VideoRegion>,
    selection: Selection,
    selection_fields: [Field; 2],
    video_selection: Selection,
    video_selection_fields: [Field; 2],
    filmstrip: filmstrip::Filmstrip,
    volume: Entity<SliderState>,
    timestamps: [Field; 3],
    dirty: [bool; 3],
    edit_resume: [bool; 3],
    _subscriptions: Vec<Subscription>,
    playback: Option<encoder::Playback>,
    resume_after_seek: bool,
    picture: Option<encoder::PreviewFrame>,
    still_preview: still_preview::StillPreview,
    player: player::Player,
    thumbnails: thumbnails::Thumbnails,
    generation: u64,
    loading: bool,
    error: Option<String>,
    input_error: Option<String>,
}

impl VideoEditor {
    fn frame_for_position(&self, position: f64) -> Option<f64> {
        if self.source.seeks_output() {
            let cutoff = model::command_milliseconds(position) as f64 / 1000.;
            let index = self.times.partition_point(|time| *time + 0.000001 < cutoff);
            self.times.get(index).or_else(|| self.times.last()).copied()
        } else {
            frame_at(&self.times, position)
        }
    }

    fn read_only(&self) -> bool {
        self.target == Target::Result
    }

    fn playing(&self) -> bool {
        self.playback.is_some() || self.resume_after_seek
    }

    fn time(&self, timestamp: Timestamp) -> f64 {
        match timestamp {
            Timestamp::Cursor => self.cursor,
            Timestamp::Start => self.start,
            Timestamp::End => self.end,
        }
    }

    fn timestamp(&self, timestamp: Timestamp) -> &Field {
        &self.timestamps[timestamp.index()]
    }

    fn sync_timestamp(&mut self, timestamp: Timestamp, window: &mut Window, cx: &mut App) {
        let value = model::sequence_time(self.time(timestamp));
        let field = self.timestamp(timestamp);
        if read(field, cx) != value {
            set(field, value, window, cx);
        }
        self.dirty[timestamp.index()] = false;
        self.edit_resume[timestamp.index()] = false;
    }

    fn sync_range(&mut self, window: &mut Window, cx: &mut App) {
        self.sync_timestamp(Timestamp::Start, window, cx);
        self.sync_timestamp(Timestamp::End, window, cx);
    }

    /// Identifies this editor in background tasks.
    fn id(&self) -> EntityId {
        self.volume.entity_id()
    }

    /// Times the pointer can be moved to.
    fn limits(&self) -> (f64, f64) {
        if self.locked {
            (self.start, self.end)
        } else {
            (0., self.duration)
        }
    }

    fn position(&mut self, position: f64, force: bool, window: &mut Window, cx: &mut App) {
        let previous = self.cursor;
        self.cursor = position.clamp(0., self.duration);
        // Playback must not undo panning away from the pointer.
        self.follow_cursor(previous, force);
        let editing = self.dirty[Timestamp::Cursor.index()]
            || self.timestamp(Timestamp::Cursor).focus_handle(cx).is_focused(window);
        if force || !editing {
            self.sync_timestamp(Timestamp::Cursor, window, cx);
        }
    }

    pub(super) fn release(mut self, cx: &mut App) {
        self.playback.take();
        if let Some(image) = self.picture.take() {
            cx.drop_image(image.image, None);
        }
        self.thumbnails.release(cx);
        self.filmstrip.release(cx);
    }
}

impl EncoderApp {
    pub(super) fn open_video_editor(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.form.sources[index].sequences.is_empty() {
            self.form
                .add_sequence(index, &self.presets.default_preset(), window, cx);
        }
        let draft = &self.form.sources[index];
        let sequence = &draft.sequences[0];
        let target = Target::Sequence {
            source: index,
            id: sequence.name.entity_id(),
        };
        let start = sequence.start_time(cx).unwrap_or(0.);
        let end = sequence.end_time(cx).ok().flatten();
        self.open_editor(target, draft.source.clone(), (start, end), window, cx);
    }

    pub(super) fn open_job_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &self.edit else {
            return;
        };
        self.open_editor(
            Target::Job,
            edit.original.source.clone(),
            (edit.start, Some(edit.end)),
            window,
            cx,
        );
    }

    /// Opens a finished encode for watching.
    pub(super) fn open_result(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let tools = self.tools.clone();
        let task = cx.background_executor().spawn(async move { tools.source(path) });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            let _ = view.update_in(cx, |this, window, cx| {
                // The user may have left the queue in the meantime.
                if this.page != Page::Queue {
                    return;
                }
                match result {
                    Ok(source) => this.open_editor(Target::Result, source, (0., None), window, cx),
                    Err(error) => this.notify(format!("Could not open the encode: {error:#}"), true, cx),
                }
            });
        })
        .detach();
    }

    fn close_editor(&mut self, cx: &mut Context<Self>) {
        let page = match self.video_editor.as_ref().map(|editor| editor.target) {
            Some(Target::Job) => Page::Edit,
            Some(Target::Result) => Page::Queue,
            _ => Page::New,
        };
        self.show(page, cx);
    }

    fn editor_settings(&self) -> Option<&SettingsForm> {
        match self.video_editor.as_ref().map(|editor| editor.target) {
            Some(Target::Sequence { id, .. }) => Some(&self.form.sequence(id).settings),
            Some(Target::Job) => self.edit.as_ref().map(|edit| &edit.settings),
            _ => None,
        }
    }

    /// Custom audio filters of the edited sequence or job.
    fn editor_filters(&self, cx: &App) -> String {
        self.editor_settings()
            .map_or_else(String::new, |settings| settings.audio_filter(cx))
    }

    fn open_editor(
        &mut self,
        target: Target,
        source: Source,
        (start, end): (f64, Option<f64>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(duration) = source.video_end() else {
            self.notify("Could not determine where the selected video stream ends.", true, cx);
            return;
        };
        let start = start.clamp(0., duration);
        let end = end.unwrap_or(duration).clamp(start, duration);
        let (regions, video_regions) = match target {
            Target::Sequence { id, .. } => {
                let sequence = self.form.sequence(id);
                (sequence.audio_regions.clone(), sequence.video_regions.clone())
            }
            Target::Job => self
                .edit
                .as_ref()
                .map(|edit| (edit.audio_regions.clone(), edit.video_regions.clone()))
                .unwrap_or_default(),
            Target::Result => Default::default(),
        };
        let volume = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(100.)
                .step(1.)
                .default_value(self.preview_volume * 100.)
        });
        let timestamps = [start, start, end].map(|time| field(&model::sequence_time(time), "", window, cx));
        let selection_fields = [(); 2].map(|_| field("", "", window, cx));
        let video_selection_fields = [(); 2].map(|_| field("", "", window, cx));
        let volume_subscription = cx.subscribe(&volume, |this, _, event: &SliderEvent, cx| {
            if let SliderEvent::Change(SliderValue::Single(value)) | SliderEvent::Release(SliderValue::Single(value)) =
                event
            {
                this.set_preview_volume(*value, cx);
            }
        });
        let mut subscriptions = vec![
            volume_subscription,
            cx.observe_window_bounds(window, |this, window, cx| this.schedule_player_resolution(window, cx)),
        ];
        for input in &selection_fields {
            subscriptions.push(
                cx.subscribe_in(input, window, |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => {
                        if this.commit_selection(window, cx) {
                            this.focus_player(window, cx);
                        }
                    }
                    InputEvent::Blur => {
                        this.commit_selection(window, cx);
                    }
                    InputEvent::Change => cx.notify(),
                    _ => {}
                }),
            );
        }
        for input in &video_selection_fields {
            subscriptions.push(
                cx.subscribe_in(input, window, |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => {
                        if this.commit_video_selection(window, cx) {
                            this.focus_player(window, cx);
                        }
                    }
                    InputEvent::Blur => {
                        this.commit_video_selection(window, cx);
                    }
                    InputEvent::Change => cx.notify(),
                    _ => {}
                }),
            );
        }
        for timestamp in Timestamp::ALL {
            subscriptions.push(cx.subscribe_in(
                &timestamps[timestamp.index()],
                window,
                move |this, input, event: &InputEvent, window, cx| {
                    let Some(editor) = this
                        .video_editor
                        .as_mut()
                        .filter(|e| e.timestamp(timestamp).entity_id() == input.entity_id())
                    else {
                        return;
                    };
                    match event {
                        InputEvent::Focus => editor.edit_resume[timestamp.index()] = editor.playing(),
                        InputEvent::Change => {
                            if !editor.dirty[timestamp.index()] {
                                editor.edit_resume[timestamp.index()] |= editor.playing();
                            }
                            editor.dirty[timestamp.index()] = true;
                        }
                        InputEvent::PressEnter { .. } => {
                            if this.commit_timestamp(timestamp, window, cx) {
                                this.focus_player(window, cx);
                            }
                        }
                        InputEvent::Blur => {
                            if editor.dirty[timestamp.index()] {
                                this.commit_timestamp(timestamp, window, cx);
                            } else {
                                editor.sync_timestamp(timestamp, window, cx);
                            }
                        }
                    }
                },
            ));
        }
        let waveform_stop = Arc::new(AtomicBool::new(false));
        self.video_editor = Some(VideoEditor {
            focus: cx.focus_handle(),
            source: source.clone(),
            target,
            start,
            end,
            cursor: start,
            duration,
            times: Vec::new(),
            locked: self.pointer_locked && target != Target::Result,
            filtered: self.preview_filters && target != Target::Result,
            drag: None,
            waveform: None,
            waveform_error: None,
            _waveform_stop: StopOnDrop(waveform_stop.clone()),
            wave_view: None,
            regions,
            video_regions,
            selection: Selection::None,
            selection_fields,
            video_selection: Selection::None,
            video_selection_fields,
            filmstrip: filmstrip::Filmstrip::default(),
            volume,
            timestamps,
            dirty: [false; 3],
            edit_resume: [false; 3],
            _subscriptions: subscriptions,
            playback: None,
            resume_after_seek: false,
            picture: None,
            still_preview: still_preview::StillPreview::default(),
            player: player::Player::default(),
            thumbnails: thumbnails::Thumbnails::default(),
            generation: 0,
            loading: true,
            error: None,
            input_error: None,
        });
        self.page = Page::VideoEditor;
        self.notice = None;
        self.focus_player(window, cx);
        self.preview_at(start, window, cx);
        self.load_filmstrip(cx);
        let editor_id = self.video_editor.as_ref().unwrap().id();
        let tools = self.tools.clone();
        let wave_source = source.clone();
        let task = cx
            .background_executor()
            .spawn(async move { encoder::waveform(&tools, &wave_source, &waveform_stop) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                if let Some(editor) = this.video_editor.as_mut().filter(|editor| editor.id() == editor_id) {
                    match result {
                        Ok(waveform) => editor.waveform = waveform.map(Arc::new),
                        Err(error) => editor.waveform_error = Some(error.to_string()),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        let tools = self.tools.clone();
        let task = cx
            .background_executor()
            .spawn(async move { encoder::frame_times(&tools, &source) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                if let Some(editor) = this.video_editor.as_mut().filter(|e| e.id() == editor_id) {
                    match result {
                        Ok(times) => editor.times = times,
                        Err(e) => editor.error = Some(e.to_string()),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn toggle_playback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        if editor.playing() {
            editor.playback.take();
            editor.resume_after_seek = false;
            editor.generation += 1;
            editor.loading = false;
            self.refresh_player_resolution(window, cx);
            cx.notify();
            return;
        }

        let (_, end) = editor.limits();
        let position = if editor.cursor >= end - 0.04 {
            editor.start
        } else {
            editor.cursor
        };
        self.start_playback(position, window, cx);
    }

    fn seek_to(&mut self, position: f64, window: &mut Window, cx: &mut Context<Self>) {
        self.load_filmstrip(cx);
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        editor.input_error = None;
        let (min, max) = editor.limits();
        let position = position.clamp(min, max);
        if editor.playing() && position < max {
            self.start_playback(position, window, cx);
        } else {
            self.preview_at(position, window, cx);
        }
    }

    fn start_playback(&mut self, position: f64, window: &mut Window, cx: &mut Context<Self>) {
        if self.video_editor.is_none() {
            return;
        }
        let size = self.player_resolution(window, true);
        let filters = self.editor_filters(cx);
        let variant = self.preview_variant(cx);
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        editor.playback.take();
        editor.resume_after_seek = false;
        editor.position(position, true, window, cx);
        editor.player.preview_size = size;
        let filters = if editor.filtered { filters } else { String::new() };
        let video = encoder::join_preview_filters(&editor.playback_effects(position), &variant);
        let video_history_start = editor.video_history_start(position, &video);
        let video = video_history_start.map_or(video, |start| {
            encoder::join_preview_filters(&editor.playback_effects(start), &variant)
        });
        editor.playback = Some(encoder::Playback::start(
            self.tools.clone(),
            editor.source.clone(),
            position,
            self.preview_volume,
            encoder::PreviewEffects {
                regions: editor.preview_regions(),
                audio: filters,
                audio_origin: editor.source.filter_origin(editor.start),
                video,
                video_history_start,
                compare: editor.player.compare,
                size,
            },
        ));
        editor.generation += 1;
        editor.loading = true;
        editor.error = None;
        let generation = editor.generation;
        let editor_id = editor.id();
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |view, cx| {
            loop {
                executor.timer(Duration::from_millis(16)).await;
                let active = view
                    .update_in(cx, |this, window, cx| {
                        let Some(editor) = this
                            .video_editor
                            .as_mut()
                            .filter(|editor| editor.id() == editor_id && editor.generation == generation)
                        else {
                            return false;
                        };
                        let Some(playback) = editor.playback.as_ref() else {
                            return false;
                        };
                        let mut finished = false;
                        let mut reached_end = false;
                        let mut changed = false;
                        let mut latest = None;
                        while let Ok(event) = playback.events.try_recv() {
                            changed = true;
                            match event {
                                encoder::PlaybackEvent::Frame(position, image) => latest = Some((position, image)),
                                encoder::PlaybackEvent::Warning(message) => editor.error = Some(message),
                                encoder::PlaybackEvent::Finished(result) => {
                                    match result {
                                        Ok(()) => reached_end = true,
                                        Err(error) => editor.error = Some(error.to_string()),
                                    }
                                    finished = true;
                                }
                            }
                        }
                        if let Some((position, image)) = latest {
                            editor.loading = false;
                            editor.position(position, false, window, cx);
                            if let Some(previous) = editor.picture.replace(image) {
                                cx.drop_image(previous.image, Some(window));
                            }
                        }
                        let (_, end) = editor.limits();
                        if !finished && editor.locked && editor.cursor >= end {
                            editor.playback.take();
                            editor.position(end, false, window, cx);
                            finished = true;
                            changed = true;
                        }
                        if finished {
                            editor.playback.take();
                            editor.loading = false;
                            if reached_end {
                                editor.position(end, false, window, cx);
                            }
                        }
                        if changed {
                            cx.notify();
                        }
                        !finished
                    })
                    .unwrap_or(false);
                if !active {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn commit_timestamp(&mut self, timestamp: Timestamp, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(editor) = self.video_editor.as_mut() else {
            return false;
        };
        let text = read(editor.timestamp(timestamp), cx);
        let parsed = (|| -> Result<f64> {
            let position = model::parse_time(&text)?;
            ensure!(
                position <= editor.duration + 0.0005,
                "Video stream #{} ends at {}.",
                editor.source.video,
                model::sequence_time(editor.duration)
            );
            let position = position.min(editor.duration);
            match timestamp {
                Timestamp::Start => ensure!(position <= editor.end, "Start must be before end."),
                Timestamp::End => ensure!(position >= editor.start, "End must be after start."),
                Timestamp::Cursor => ensure!(
                    !editor.locked || (editor.start - 0.0005..=editor.end + 0.0005).contains(&position),
                    "The pointer is locked to the selected area."
                ),
            }
            Ok(position)
        })();
        match parsed {
            Ok(position) => {
                // Keep the exact frame time if its millisecond display has not changed.
                let position = if model::sequence_time(editor.time(timestamp)) == text.trim() {
                    editor.time(timestamp)
                } else {
                    position
                };
                editor.resume_after_seek |= editor.edit_resume[timestamp.index()];
                self.change_timestamp(timestamp, position, window, cx);
                true
            }
            Err(error) => {
                editor.input_error = Some(format!("{}: {error}", timestamp.title()));
                cx.notify();
                false
            }
        }
    }

    /// Applies the typed time and leaves the field when something else is
    /// clicked, before the click itself is handled.
    fn leave_timestamp(&mut self, timestamp: Timestamp, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.video_editor.as_ref() else {
            return;
        };
        if !editor.timestamp(timestamp).focus_handle(cx).is_focused(window) {
            return;
        }
        if editor.dirty[timestamp.index()] {
            self.commit_timestamp(timestamp, window, cx);
        }
        self.focus_player(window, cx);
    }

    fn change_timestamp(&mut self, timestamp: Timestamp, position: f64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        match timestamp {
            Timestamp::Start => editor.start = position.min(editor.end),
            Timestamp::End => editor.end = position.max(editor.start),
            Timestamp::Cursor => {}
        }
        if timestamp != Timestamp::Cursor {
            editor.update_audio();
            editor.sync_selection(window, cx);
            editor.sync_video_selection(window, cx);
            editor.sync_timestamp(timestamp, window, cx);
        }
        let position = if timestamp == Timestamp::Cursor {
            position
        } else {
            editor.time(timestamp)
        };
        self.seek_to(position, window, cx);
    }

    fn step_timestamp(&mut self, timestamp: Timestamp, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        let time = editor.time(timestamp);
        let time = if timestamp == Timestamp::Cursor {
            editor.frame_for_position(time).unwrap_or(time)
        } else {
            time
        };
        let next = adjacent_frame(&editor.times, time, forward);
        let Some(next) = next else { return };
        self.change_timestamp(timestamp, next, window, cx);
    }

    fn mark_boundary(&mut self, start: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        let cursor = editor.frame_for_position(editor.cursor).unwrap_or(editor.cursor);
        if start {
            editor.start = cursor.min(editor.end);
        } else {
            editor.end = cursor.max(editor.start);
        }
        editor.update_audio();
        editor.sync_selection(window, cx);
        editor.sync_video_selection(window, cx);
        editor.sync_timestamp(if start { Timestamp::Start } else { Timestamp::End }, window, cx);
        editor.input_error = None;
        // Filter times are relative to the start, so apply them again.
        if start && editor.playing() || !editor.video_regions.is_empty() {
            let position = editor.cursor;
            self.seek_to(position, window, cx);
        }
        self.load_filmstrip(cx);
        cx.notify();
    }

    fn toggle_preview_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preview_filters = !self.preview_filters;
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        editor.filtered = self.preview_filters;
        let position = editor.cursor;
        self.seek_to(position, window, cx);
        cx.notify();
    }

    fn toggle_pointer_lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pointer_locked = !self.pointer_locked;
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        editor.locked = self.pointer_locked;
        let cursor = editor.cursor;
        let (min, max) = editor.limits();
        if !(min..=max).contains(&cursor) {
            self.seek_to(cursor.clamp(min, max), window, cx);
        }
        cx.notify();
    }

    fn finish_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        match editor.drag.take() {
            Some(Drag::Timestamp(timestamp)) => {
                editor.update_audio();
                editor.sync_selection(window, cx);
                editor.sync_video_selection(window, cx);
                let position = editor.time(timestamp);
                self.seek_to(position, window, cx);
            }
            Some(Drag::Wave {
                kind: WaveDrag::Scrub, ..
            }) => {
                let position = editor.cursor;
                self.seek_to(position, window, cx);
            }
            // A click without dragging moves the pointer.
            Some(Drag::Wave {
                kind,
                anchor,
                moved: false,
            }) => {
                if matches!(kind, WaveDrag::Select) {
                    editor.selection = Selection::None;
                    editor.sync_selection(window, cx);
                }
                self.seek_to(milliseconds(anchor), window, cx);
            }
            Some(Drag::Wave { .. } | Drag::Pan(_)) => cx.notify(),
            Some(Drag::Filmstrip { anchor, moved: false }) => {
                editor.video_selection = Selection::None;
                editor.sync_video_selection(window, cx);
                self.seek_to(anchor, window, cx);
            }
            Some(Drag::PlayerResize { .. }) => {
                self.refresh_player_resolution(window, cx);
                cx.notify();
            }
            Some(Drag::Filmstrip { .. } | Drag::Comparison) => cx.notify(),
            None => {}
        }
    }

    pub(super) fn video_editor_view(&self, cx: &mut Context<Self>) -> Div {
        let e = self.video_editor.as_ref().unwrap();
        let editable = !e.read_only();
        let timestamp_controls = |timestamp: Timestamp, cx: &mut Context<Self>| {
            let title = timestamp.title();
            div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .gap_1()
                .child(
                    button(format!("{title}-previous"), "◀")
                        .small()
                        .disabled(e.times.is_empty())
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.step_timestamp(timestamp, false, window, cx)),
                        ),
                )
                .child(
                    div()
                        .w(px(106.))
                        .flex_shrink_0()
                        .on_mouse_down_out(
                            cx.listener(move |this, _, window, cx| this.leave_timestamp(timestamp, window, cx)),
                        )
                        .child(Input::new(e.timestamp(timestamp)).small().aria_label(title)),
                )
                .child(
                    button(format!("{title}-next"), "▶")
                        .small()
                        .disabled(e.times.is_empty())
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.step_timestamp(timestamp, true, window, cx)),
                        ),
                )
        };
        let control = |timestamp: Timestamp, cx: &mut Context<Self>| {
            let title = timestamp.title();
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .h(px(24.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(label(title))
                        .when(timestamp != Timestamp::Cursor, |el| {
                            let start = timestamp == Timestamp::Start;
                            el.child(
                                button(format!("set-{title}"), if start { "Set start" } else { "Set end" })
                                    .xsmall()
                                    .on_click(
                                        cx.listener(move |this, _, window, cx| this.mark_boundary(start, window, cx)),
                                    ),
                            )
                        }),
                )
                .child(timestamp_controls(timestamp, cx))
        };
        div()
            .track_focus(&e.focus)
            .capture_key_down(cx.listener(Self::video_shortcut))
            .flex()
            .flex_col()
            .gap_4()
            .child(self.editor_heading(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(self.player_picture(cx))
                    .child(self.player_resize_handle(cx)),
            )
            .child(self.player_toolbar(cx))
            .child(self.player_timeline(cx))
            .child(div().flex().gap_3().map(|el| {
                if editable {
                    el.justify_between()
                        .child(control(Timestamp::Start, cx))
                        .child(control(Timestamp::Cursor, cx))
                        .child(control(Timestamp::End, cx))
                } else {
                    el.justify_center().child(control(Timestamp::Cursor, cx))
                }
            }))
            .when_some(e.error.clone(), |el, error| el.child(label(error)))
            .when_some(e.input_error.clone(), |el, error| {
                el.child(div().text_color(rgb(RED)).text_sm().child(error))
            })
            .when(editable, |el| el.child(self.video_effects_view(cx)))
            .child(self.waveform_view(cx))
            .when_some(self.editor_sequences(cx), |el, sequences| el.child(sequences))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        button("video-editor-cancel", if editable { "Cancel" } else { "Back to queue" })
                            .on_click(cx.listener(|this, _, _, cx| this.close_editor(cx))),
                    )
                    .when(editable, |el| {
                        el.child(button("video-editor-save", "Apply").primary().on_click(cx.listener(
                            |this, _, window, cx| {
                                if this.save_editor(window, cx) {
                                    this.close_editor(cx);
                                }
                            },
                        )))
                    }),
            )
    }

    pub(super) fn fullscreen_video_view(&self, cx: &mut Context<Self>) -> Div {
        let editor = self.video_editor.as_ref().unwrap();
        div()
            .size_full()
            .bg(rgb(0x111111))
            .text_color(rgb(TEXT))
            .track_focus(&editor.focus)
            .capture_key_down(cx.listener(Self::video_shortcut))
            .flex()
            .flex_col()
            .child(self.player_picture(cx))
            .when_some(editor.error.clone(), |el, error| el.child(label(error)))
            .child(
                div()
                    .px_4()
                    .py_2()
                    .bg(rgb(BG))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.player_toolbar(cx))
                    .child(self.player_timeline(cx)),
            )
    }

    fn player_toolbar(&self, cx: &mut Context<Self>) -> Div {
        let e = self.video_editor.as_ref().unwrap();
        let editable = !e.read_only();
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(
                Button::new("play-pause")
                    .icon(if e.playing() {
                        gpui_kit::assets::IconName::Pause
                    } else {
                        gpui_kit::assets::IconName::Play
                    })
                    .tooltip(if e.playing() { "Pause" } else { "Play" })
                    .accessibility_label(if e.playing() { "Pause" } else { "Play" })
                    .primary()
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_playback(window, cx))),
            )
            .when(editable, |el| {
                el.child(
                    Button::new("pointer-lock")
                        .icon(if e.locked {
                            gpui_kit::assets::IconName::Lock
                        } else {
                            gpui_kit::assets::IconName::LockOpen
                        })
                        .toggled(e.locked)
                        .accessibility_label(if e.locked {
                            "Unlock pointer"
                        } else {
                            "Lock pointer to selected area"
                        })
                        .tooltip(if e.locked {
                            "Allow the pointer outside the selected area"
                        } else {
                            "Keep the pointer inside the selected area"
                        })
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_pointer_lock(window, cx))),
                )
                .child(
                    button(
                        "preview-filters",
                        if e.filtered { "Effects: on" } else { "Effects: off" },
                    )
                    .toggled(e.filtered)
                    .tooltip(if e.filtered {
                        "Preview the original video and audio"
                    } else {
                        "Preview the video and audio effects"
                    })
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_preview_filters(window, cx))),
                )
            })
            .child(div().flex_1())
            .child(label("Volume"))
            .child(
                div()
                    .w(px(110.))
                    .flex_shrink_0()
                    .child(Slider::new(&e.volume).accessibility_label("Volume")),
            )
            .child(
                div()
                    .w(px(38.))
                    .flex_shrink_0()
                    .child(label(format!("{:.0}%", self.preview_volume * 100.))),
            )
            .child(self.player_buttons(cx))
            .child(self.shortcuts_button(cx))
    }

    fn player_timeline(&self, cx: &mut Context<Self>) -> Div {
        let editor = self.video_editor.as_ref().unwrap();
        div().flex().flex_col().child(self.timeline_view(cx)).child(
            div()
                .flex()
                .justify_between()
                .child(label(model::sequence_time(0.)))
                .child(label(model::sequence_time(editor.duration))),
        )
    }
}
