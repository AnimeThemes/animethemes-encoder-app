use super::*;

impl EncoderApp {
    pub(super) fn browse_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Select source videos".into()),
        });
        self.analyzing = true;
        cx.notify();
        let tools = self.tools.clone();
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |view, cx| {
            let paths = match receiver.await {
                Ok(Ok(Some(paths))) => paths,
                other => {
                    let _ = view.update_in(cx, |this, _, cx| {
                        this.analyzing = false;
                        if let Ok(Err(error)) = other {
                            this.notify(error.to_string(), true, cx);
                        }
                        cx.notify();
                    });
                    return;
                }
            };
            let results = executor
                .spawn(async move {
                    paths
                        .into_iter()
                        .map(|path| {
                            let result = tools.source(path.clone());
                            (path, result)
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.analyzing = false;
                this.add_sources(results, window, cx);
            });
        })
        .detach();
    }

    /// Adds the selected videos and opens the first one in the video editor.
    fn add_sources(&mut self, results: Vec<(PathBuf, Result<Source>)>, window: &mut Window, cx: &mut Context<Self>) {
        let mut errors = Vec::new();
        let mut added = 0;
        let mut selected = None;
        let preset = self.presets.default_preset();
        for (path, result) in results {
            match result {
                Ok(source) => {
                    let existing = self.form.sources.iter().position(|s| s.source.path == path);
                    selected = selected.or(existing).or(Some(self.form.sources.len()));
                    if existing.is_some() {
                        continue;
                    }
                    if read(&self.form.directory, cx).is_empty() {
                        if let Some(parent) = source.path.parent() {
                            set(&self.form.directory, parent.to_string_lossy().to_string(), window, cx);
                        }
                    }
                    self.form.add_source(source, &preset, window, cx);
                    added += 1;
                }
                Err(error) => errors.push(format!("{}: {error:#}", filename(&path))),
            }
        }
        if let Some(index) = selected.filter(|_| self.page == Page::New) {
            self.open_video_editor(index, window, cx);
        }
        if !errors.is_empty() {
            self.notify(errors.join("\n"), true, cx);
        } else if added > 1 {
            self.notify(format!("Added {added} source videos."), false, cx);
        }
    }

    pub(super) fn browse_directory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let receive = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose WebM output directory".into()),
        });
        cx.spawn_in(window, async move |view, cx| match receive.await {
            Ok(Ok(Some(paths))) => {
                if let Some(path) = paths.first() {
                    let _ = view.update_in(cx, |this, window, cx| {
                        set(&this.form.directory, path.to_string_lossy().to_string(), window, cx);
                        cx.notify();
                    });
                }
            }
            Ok(Err(error)) => {
                let _ = view.update_in(cx, |this, _, cx| this.notify(error.to_string(), true, cx));
            }
            _ => {}
        })
        .detach();
    }

    pub(super) fn import_commands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Import batch encoder command files".into()),
        });

        self.importing = true;
        cx.notify();
        let tools = self.tools.clone();
        let executor = cx.background_executor().clone();

        cx.spawn_in(window, async move |view, cx| {
            let results = match receiver.await {
                Ok(Ok(Some(paths))) => {
                    executor
                        .spawn(async move {
                            paths
                                .into_iter()
                                .map(|path| encoder::import_commands(&tools, &path))
                                .collect::<Vec<_>>()
                        })
                        .await
                }
                Ok(Err(error)) => vec![Err(error)],
                _ => Vec::new(),
            };

            let _ = view.update_in(cx, |this, _, cx| {
                this.importing = false;
                let mut added = 0;
                let mut errors = Vec::new();

                for result in results {
                    match result.and_then(|jobs| this.queue.add(jobs, false)) {
                        Ok(count) => added += count,
                        Err(error) => errors.push(format!("{error:#}")),
                    }
                }

                if !errors.is_empty() {
                    this.notify(format!("Imported {added} encode(s).\n{}", errors.join("\n")), true, cx);
                } else if added > 0 {
                    this.filter = Filter::All;
                    this.notify(format!("Imported {added} encode(s)."), false, cx);
                } else {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn add_encodes(&mut self, queued: bool, start: bool, cx: &mut Context<Self>) {
        let result = self
            .form
            .encodes(cx)
            .and_then(|encodes| self.queue.add(encodes, queued));
        match result {
            Ok(count) => {
                if start {
                    self.queue.paused = false;
                }
                self.queue.tick();
                self.form.clear();
                self.page = Page::Queue;
                self.filter = Filter::All;
                self.notify(format!("Added {count} encode(s)."), false, cx);
            }
            Err(error) => self.notify(format!("{error:#}"), true, cx),
        }
    }

    pub(super) fn save_preset(&mut self, target: SettingsTarget, window: &mut Window, cx: &mut Context<Self>) {
        let result = (|| {
            ensure!(!self.settings_readonly(target), "Built-in presets are read-only.");
            let preset = self.settings(target).preset(cx)?;
            ensure!(!preset.name.is_empty(), "Enter a preset name.");
            let mut presets = self.presets.clone();
            if let Some(existing) = presets.presets.iter_mut().find(|p| p.name == preset.name) {
                *existing = preset;
            } else {
                presets.presets.push(preset);
            }
            presets.save()?;
            self.presets = presets;
            self.refresh_default_preset_selector(window, cx);
            Ok(())
        })();
        match result {
            Ok(()) => self.notify("Preset saved.", false, cx),
            Err(error) => self.notify(format!("{error:#}"), true, cx),
        }
    }

    pub(super) fn delete_preset(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut presets = self.presets.clone();
        presets.presets.retain(|p| p.name != name);
        if presets.default_name.as_deref() == Some(name) {
            presets.default_name = None;
        }
        match presets.save() {
            Ok(()) => {
                self.presets = presets;
                self.refresh_default_preset_selector(window, cx);
                self.notify("Preset removed.", false, cx);
            }
            Err(error) => self.notify(format!("{error:#}"), true, cx),
        }
    }

    pub(super) fn validate_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let receive = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Select WebMs to validate".into()),
        });
        let tools = self.tools.clone();
        let executor = cx.background_executor().clone();
        self.validation_running = true;
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(paths))) = receive.await {
                for path in paths {
                    let file = path.clone();
                    let tools = tools.clone();
                    let issues = executor
                        .spawn(async move { encoder::validate(&tools, &file).map_err(|error| format!("{error:#}")) })
                        .await;
                    let _ = view.update_in(cx, |this, _, cx| {
                        this.validation.retain(|entry| entry.path != path);
                        this.validation.push(Validation { path, issues });
                        cx.notify();
                    });
                }
            }
            let _ = view.update_in(cx, |this, _, cx| {
                this.validation_running = false;
                cx.notify();
            });
        })
        .detach();
    }
}
