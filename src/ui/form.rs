use super::*;

pub(super) type Field = Entity<InputState>;

pub(super) fn field(value: &str, _placeholder: &str, window: &mut Window, cx: &mut App) -> Field {
    cx.new(|cx| InputState::new(window, cx).default_value(value.to_owned()))
}

pub(super) fn read(field: &Field, cx: &App) -> String {
    field.read(cx).value().to_string()
}

pub(super) fn set(field: &Field, value: impl Into<String>, window: &mut Window, cx: &mut App) {
    let value = value.into();
    field.update(cx, |field, cx| field.set_value(value, window, cx));
}

fn numbers(fields: &[Field], cx: &App) -> Result<Vec<u32>> {
    let mut values = Vec::new();

    for field in fields {
        let value = read(field, cx);
        let value = value
            .trim()
            .parse::<u32>()
            .context("Enter a whole number in each value field.")?;
        if !values.contains(&value) {
            values.push(value);
        }
    }
    Ok(values)
}

pub(super) fn lists(values: &[u32]) -> String {
    values.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")
}

fn number_fields(values: &[u32], placeholder: &str, window: &mut Window, cx: &mut App) -> Vec<Field> {
    values
        .iter()
        .map(|value| field(&value.to_string(), placeholder, window, cx))
        .collect()
}

pub(super) struct SettingsForm {
    pub tab: SettingsTab,
    pub crfs: Vec<Field>,
    pub bitrates: Vec<Field>,
    pub max_bitrates: Vec<Field>,
    pub threads: Field,
    pub audio: Vec<Field>,
    pub filters: Vec<VideoFilterField>,
    pub preset_name: Field,
    pub modes: Vec<Mode>,
    pub limit: bool,
}

pub(super) struct VideoFilterField {
    pub value: Field,
    pub suffix: Field,
}

impl VideoFilterField {
    pub fn new(filter: Option<VideoFilter>, window: &mut Window, cx: &mut App) -> Self {
        let graph = filter.as_ref().map_or(
            "",
            |filter| {
                if filter.graph.is_empty() { "null" } else { &filter.graph }
            },
        );
        Self {
            value: field(graph, "", window, cx),
            suffix: field(filter.as_ref().map_or("", |filter| filter.suffix()), "", window, cx),
        }
    }
}

impl SettingsForm {
    pub fn new(preset: &Preset, window: &mut Window, cx: &mut App) -> Self {
        Self {
            tab: SettingsTab::Vp9,
            crfs: number_fields(&preset.crfs, "18", window, cx),
            bitrates: number_fields(&preset.bitrates, "5600", window, cx),
            max_bitrates: number_fields(&preset.max_bitrates, "6400", window, cx),
            threads: field(&preset.threads.to_string(), "4", window, cx),
            audio: model::split_filters(&preset.audio_filter)
                .iter()
                .map(|graph| field(graph, "FFmpeg audio filter", window, cx))
                .collect(),
            filters: preset
                .filters
                .iter()
                .map(|filter| VideoFilterField::new(Some(filter.clone()), window, cx))
                .collect(),
            preset_name: field(&preset.name, "Preset name", window, cx),
            modes: preset.modes.clone(),
            limit: preset.limit_size,
        }
    }

    pub fn audio_filter(&self, cx: &App) -> String {
        self.audio
            .iter()
            .map(|field| read(field, cx))
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(",")
    }

    pub fn video_filters(&self, cx: &App) -> Vec<VideoFilter> {
        let mut filters = Vec::<VideoFilter>::new();
        let builtins = model::video_filters();
        for (index, row) in self.filters.iter().enumerate() {
            let graph = read(&row.value, cx);
            let graph = graph.trim();
            let suffix = read(&row.suffix, cx);
            let suffix = suffix.trim();
            if graph.is_empty() && suffix.is_empty() {
                continue;
            }
            let graph = if graph == "null" { "" } else { graph };
            let name = if !suffix.is_empty() {
                suffix.to_owned()
            } else {
                builtins
                    .iter()
                    .find(|filter| filter.graph == graph)
                    .map(|filter| filter.name.clone())
                    .unwrap_or_else(|| format!("custom-{}", index + 1))
            };
            if filters
                .iter()
                .any(|filter| filter.name == name && filter.graph == graph)
            {
                continue;
            }
            filters.push(VideoFilter {
                name,
                graph: graph.to_owned(),
            });
        }
        if filters.is_empty() {
            filters.push(builtins[0].clone());
        }
        filters
    }

    pub fn preset(&self, cx: &App) -> Result<Preset> {
        let preset = Preset {
            name: read(&self.preset_name, cx).trim().to_owned(),
            modes: self.modes.clone(),
            crfs: numbers(&self.crfs, cx)?,
            bitrates: numbers(&self.bitrates, cx)?,
            max_bitrates: numbers(&self.max_bitrates, cx)?,
            threads: read(&self.threads, cx)
                .trim()
                .parse()
                .context("Invalid thread count.")?,
            filters: self.video_filters(cx),
            audio_filter: self.audio_filter(cx),
            limit_size: self.limit,
        };
        preset.validate()?;
        Ok(preset)
    }

    pub fn apply(&mut self, preset: &Preset, window: &mut Window, cx: &mut App) {
        let tab = self.tab;
        *self = Self::new(preset, window, cx);
        self.tab = tab;
    }
}

pub(super) struct SequenceDraft {
    _subscriptions: [Subscription; 3],
    pub name: Field,
    pub start: Field,
    pub end: Field,
    start_frame: Option<f64>,
    end_frame: Option<f64>,
    pub audio_regions: Vec<model::AudioRegion>,
    pub video_regions: Vec<model::VideoRegion>,
    pub settings: SettingsForm,
}

impl SequenceDraft {
    fn new(preset: &Preset, window: &mut Window, cx: &mut Context<EncoderApp>) -> Self {
        let name = field("", "Output name", window, cx);
        let subscription = cx.subscribe(&name, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });

        let start = field("00:00.000", "", window, cx);
        let end = field("", "End of video", window, cx);
        let [start_subscription, end_subscription] = [&start, &end].map(|input| {
            cx.subscribe_in(input, window, |_, input, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => window.blur(cx),
                InputEvent::Blur => {
                    let text = read(input, cx);
                    if let Ok(time) = model::parse_time(&text) {
                        let value = model::sequence_time(time);
                        if value != text {
                            set(input, value, window, cx);
                        }
                    }
                    cx.notify();
                }
                _ => {}
            })
        });

        Self {
            _subscriptions: [subscription, start_subscription, end_subscription],
            name,
            start,
            end,
            start_frame: None,
            end_frame: None,
            audio_regions: Vec::new(),
            video_regions: Vec::new(),
            settings: SettingsForm::new(preset, window, cx),
        }
    }

    pub fn start_time(&self, cx: &App) -> Result<f64> {
        let text = read(&self.start, cx);
        match self
            .start_frame
            .filter(|time| model::sequence_time(*time) == text.trim())
        {
            Some(time) => Ok(time),
            None => model::parse_time(&text),
        }
    }

    pub fn end_time(&self, cx: &App) -> Result<Option<f64>> {
        let text = read(&self.end, cx);
        if text.trim().is_empty() {
            return Ok(None);
        }
        match self.end_frame.filter(|time| model::sequence_time(*time) == text.trim()) {
            Some(time) => Ok(Some(time)),
            None => model::parse_time(&text).map(Some),
        }
    }

    pub fn set_start(&mut self, time: f64, window: &mut Window, cx: &mut App) {
        self.start_frame = Some(time);
        set(&self.start, model::sequence_time(time), window, cx);
    }

    pub fn set_end(&mut self, time: f64, window: &mut Window, cx: &mut App) {
        self.end_frame = Some(time);
        set(&self.end, model::sequence_time(time), window, cx);
    }
}

pub(super) struct SourceDraft {
    pub source: Source,
    pub sequences: Vec<SequenceDraft>,
    pub video_selector: stream_select::StreamSelector,
    pub audio_selector: stream_select::StreamSelector,
    _stream_subscriptions: [Subscription; 2],
}

impl SourceDraft {
    pub fn output_name(&self, index: usize, cx: &App) -> String {
        let name = read(&self.sequences[index].name, cx);
        if !name.trim().is_empty() {
            return name.trim().to_owned();
        }
        let stem = self
            .source
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("encode");
        if self.sequences.len() > 1 {
            format!("{stem}-{}", index + 1)
        } else {
            stem.to_owned()
        }
    }
}

pub(super) struct Form {
    pub sources: Vec<SourceDraft>,
    pub directory: Field,
}

impl Form {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        Self {
            sources: Vec::new(),
            directory: field("", "Output directory", window, cx),
        }
    }

    pub fn sequence(&self, id: EntityId) -> &SequenceDraft {
        self.sources
            .iter()
            .flat_map(|source| &source.sequences)
            .find(|sequence| sequence.name.entity_id() == id)
            .expect("Sequence is part of the visible form")
    }

    pub fn sequence_mut(&mut self, id: EntityId) -> &mut SequenceDraft {
        self.sources
            .iter_mut()
            .flat_map(|source| &mut source.sequences)
            .find(|sequence| sequence.name.entity_id() == id)
            .expect("Sequence is part of the visible form")
    }

    pub fn add_source(&mut self, source: Source, preset: &Preset, window: &mut Window, cx: &mut Context<EncoderApp>) {
        let (video_selector, video_subscription) = stream_select::stream_selector(&source, true, window, cx);
        let (audio_selector, audio_subscription) = stream_select::stream_selector(&source, false, window, cx);
        self.sources.push(SourceDraft {
            source,
            sequences: vec![SequenceDraft::new(preset, window, cx)],
            video_selector,
            audio_selector,
            _stream_subscriptions: [video_subscription, audio_subscription],
        });
    }

    pub fn add_sequence(&mut self, source: usize, default: &Preset, window: &mut Window, cx: &mut Context<EncoderApp>) {
        let preset = self.sources[source]
            .sequences
            .last()
            .and_then(|sequence| sequence.settings.preset(cx).ok());

        self.sources[source]
            .sequences
            .push(SequenceDraft::new(preset.as_ref().unwrap_or(default), window, cx));
    }

    pub fn remove_source(&mut self, source: usize) {
        self.sources.remove(source);
    }

    pub fn remove_sequence(&mut self, source: usize, sequence: usize) {
        self.sources[source].sequences.remove(sequence);
    }

    pub fn clear(&mut self) {
        self.sources.clear();
    }

    pub fn sequence_count(&self) -> usize {
        self.sources.iter().map(|source| source.sequences.len()).sum()
    }

    pub fn encodes(&self, cx: &App) -> Result<Vec<model::Encode>> {
        ensure!(self.sequence_count() > 0, "Add at least one sequence.");
        let output_dir = PathBuf::from(read(&self.directory, cx).trim());
        let mut encodes = Vec::new();

        for draft in &self.sources {
            for (index, sequence) in draft.sequences.iter().enumerate() {
                let start = sequence.start_time(cx)?;
                let end = sequence
                    .end_time(cx)?
                    .or(draft.source.video_end())
                    .context("Could not determine the end of the selected video stream.")?;

                let name = draft.output_name(index, cx);

                let mut preset = sequence
                    .settings
                    .preset(cx)
                    .with_context(|| format!("Sequence {name}"))?;
                add_regions(&mut preset, &draft.source, &sequence.audio_regions, start, end);
                let sequence_encodes = model::expand_sequence(
                    &draft.source,
                    &output_dir,
                    &name,
                    start,
                    end,
                    &preset,
                    &sequence.video_regions,
                )
                .with_context(|| format!("Sequence {name}"))?;
                encodes.extend(sequence_encodes);
            }
        }

        Ok(encodes)
    }
}

/// Adds the audio effects from the video editor before the custom filters.
fn add_regions(preset: &mut Preset, source: &Source, regions: &[model::AudioRegion], start: f64, end: f64) {
    let origin = source.filter_origin(start);
    let mut audio = model::audio_region_filters(regions, start, end, origin);
    if !preset.audio_filter.is_empty() {
        audio.push(std::mem::take(&mut preset.audio_filter));
    }
    preset.audio_filter = audio.join(",");
}

pub(super) fn effects_label(regions: &[model::AudioRegion]) -> Div {
    label(format!(
        "Audio effects from the video editor: {}",
        regions
            .iter()
            .map(|region| region.effect.label())
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

pub(super) struct EditForm {
    pub id: u64,
    pub previous: Status,
    pub original: model::Encode,
    pub start: f64,
    pub end: f64,
    pub audio_regions: Vec<model::AudioRegion>,
    pub video_regions: Vec<model::VideoRegion>,
    pub name: Field,
    pub settings: SettingsForm,
}

impl EditForm {
    pub fn new(id: u64, previous: Status, original: model::Encode, window: &mut Window, cx: &mut App) -> Self {
        let (start, end) = (original.start, original.end);
        let mut preset = original.preset();
        let mut audio_regions = Vec::new();
        // Without the editor, the effects stay editable as filters.
        if video_editor::available(&original.source) {
            (audio_regions, preset.audio_filter) =
                model::take_audio_regions(&preset.audio_filter, start, end, original.source.filter_origin(start));
        }
        Self {
            id,
            previous,
            name: field(&original.base_name, "Output name", window, cx),
            settings: SettingsForm::new(&preset, window, cx),
            start,
            end,
            audio_regions,
            video_regions: original.video_regions.clone(),
            original,
        }
    }

    pub fn encodes(&self, cx: &App) -> Result<Vec<model::Encode>> {
        let name = read(&self.name, cx);
        let name = name.trim().trim_end_matches(".webm");
        model::validate_name(name)?;
        let directory = self.original.output.parent().context("Invalid output directory.")?;
        let mut preset = self.settings.preset(cx)?;
        add_regions(
            &mut preset,
            &self.original.source,
            &self.audio_regions,
            self.start,
            self.end,
        );
        let mut encodes = model::expand_sequence(
            &self.original.source,
            directory,
            name,
            self.start,
            self.end,
            &preset,
            &self.video_regions,
        )?;

        if encodes.len() == 1 {
            encodes[0].output = self.original.renamed_output(&encodes[0]);
            if encodes[0].base_name == self.original.base_name {
                encodes[0].renamed_commands = self.original.renamed_commands.clone();
            }
        }
        for encode in &mut encodes {
            encode.command_file = self.original.command_file.clone();
            encode.clean_commands = self.original.clean_commands;
        }
        Ok(encodes)
    }
}
