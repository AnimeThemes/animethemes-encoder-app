use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, ensure};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable, Selectable, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::encoder::{self, Tools};
use crate::model::{self, Mode, Preset, Source, VideoFilter};
use crate::queue::{Job, Queue, Status};

mod actions;
mod components;
mod edit_view;
mod encode_view;
mod ffmpeg_view;
mod form;
mod layout;
mod notification_view;
mod presets_view;
mod queue_view;
mod settings_view;
mod stream_select;
pub mod theme;
mod update_view;
mod validation_view;
mod video_editor;

use components::*;
use form::*;
use theme::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Queue,
    New,
    VideoEditor,
    Edit,
    Presets,
    Validate,
    Notifications,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsTarget {
    Sequence(EntityId),
    Preset,
    Edit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Vp9,
    Video,
    Audio,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Active,
    Pending,
    Finished,
}

struct Validation {
    path: PathBuf,
    issues: Result<Vec<String>, String>,
}

pub struct EncoderApp {
    page: Page,
    filter: Filter,
    form: Form,
    preset_editor: SettingsForm,
    preset_readonly: bool,
    edit: Option<EditForm>,
    video_editor: Option<video_editor::VideoEditor>,
    sidebar_collapsed: bool,
    preview_volume: f32,
    pointer_locked: bool,
    preview_filters: bool,
    queue: Queue,
    tools: Tools,
    ffmpeg_version: Option<Result<encoder::ToolVersion, String>>,
    ffmpeg_downloading: bool,
    ffmpeg_download: Option<encoder::PreparedFfmpeg>,
    update: Option<crate::updater::Update>,
    updating: bool,
    presets: model::PresetLibrary,
    default_preset_selector: presets_view::PresetSelector,
    _default_preset_subscription: Subscription,
    notice: Option<(String, bool)>,
    selected_job: Option<u64>,
    analyzing: bool,
    importing: bool,
    exporting: bool,
    validation_running: bool,
    validation: Vec<Validation>,
}

impl EncoderApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let tools = Tools::discover();
        let (presets, notice) = match model::PresetLibrary::load() {
            Ok(presets) => (presets, None),
            Err(error) => (
                model::PresetLibrary::default(),
                Some((format!("Could not load presets: {error:#}"), true)),
            ),
        };
        let (default_preset_selector, default_preset_subscription) =
            Self::default_preset_selector(&presets, window, cx);
        let queue = Queue::new(tools.clone());
        let version_tools = tools.clone();
        let version_task = cx.background_executor().spawn(async move { version_tools.version() });
        cx.spawn(async move |view, cx| {
            let result = version_task.await;
            let _ = view.update(cx, |this, cx| {
                this.ffmpeg_version = Some(result.map_err(|error| format!("{error:#}")));
                cx.notify();
            });
        })
        .detach();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            loop {
                executor.timer(Duration::from_millis(200)).await;
                if view
                    .update(cx, |this, cx| {
                        if this.queue.tick() {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            page: Page::Queue,
            filter: Filter::All,
            form: Form::new(window, cx),
            preset_editor: SettingsForm::new(&Preset::default(), window, cx),
            preset_readonly: true,
            edit: None,
            video_editor: None,
            sidebar_collapsed: false,
            preview_volume: 0.7,
            pointer_locked: false,
            preview_filters: true,
            queue,
            tools,
            ffmpeg_version: None,
            ffmpeg_downloading: false,
            ffmpeg_download: None,
            update: None,
            updating: false,
            presets,
            default_preset_selector,
            _default_preset_subscription: default_preset_subscription,
            notice,
            selected_job: None,
            analyzing: false,
            importing: false,
            exporting: false,
            validation_running: false,
            validation: Vec::new(),
        }
    }

    fn notify(&mut self, message: impl Into<String>, error: bool, cx: &mut Context<Self>) {
        self.notice = Some((message.into(), error));
        cx.notify();
    }

    fn show(&mut self, page: Page, cx: &mut Context<Self>) {
        if page != Page::Edit {
            if let Some(edit) = self.edit.take() {
                self.queue.cancel_edit(edit.id, edit.previous);
            }
        }
        if page != Page::VideoEditor {
            if let Some(editor) = self.video_editor.take() {
                editor.release(cx);
            }
        }
        self.page = page;
        self.notice = None;
        cx.notify();
    }

    fn settings(&self, target: SettingsTarget) -> &SettingsForm {
        match target {
            SettingsTarget::Sequence(id) => &self.form.sequence(id).settings,
            SettingsTarget::Preset => &self.preset_editor,
            SettingsTarget::Edit => &self.edit.as_ref().expect("Edit page requires a job").settings,
        }
    }

    fn settings_readonly(&self, target: SettingsTarget) -> bool {
        target == SettingsTarget::Preset && self.preset_readonly
    }

    fn settings_mut(&mut self, target: SettingsTarget) -> &mut SettingsForm {
        match target {
            SettingsTarget::Sequence(id) => &mut self.form.sequence_mut(id).settings,
            SettingsTarget::Preset => &mut self.preset_editor,
            SettingsTarget::Edit => &mut self.edit.as_mut().expect("Edit page requires a job").settings,
        }
    }
}
