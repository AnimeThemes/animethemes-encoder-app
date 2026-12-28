use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::{BuiltinPreset, Preset};

fn preset_path() -> Result<PathBuf> {
    Ok(dirs::config_dir()
        .context("Configuration directory is unavailable.")?
        .join("AnimeThemes Encoder")
        .join("presets.json"))
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct PresetLibrary {
    pub presets: Vec<Preset>,
    #[serde(default)]
    pub default_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_builtin: Option<BuiltinPreset>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum PresetFile {
    Library(PresetLibrary),
    Legacy(Vec<Preset>),
}

impl PresetLibrary {
    pub fn load() -> Result<Self> {
        Self::read(&preset_path()?)
    }

    pub fn save(&self) -> Result<()> {
        self.write(&preset_path()?)
    }

    pub fn default_preset(&self) -> Preset {
        self.selected_saved()
            .cloned()
            .unwrap_or_else(|| self.default_builtin.unwrap_or_default().settings())
    }

    pub fn selected_saved(&self) -> Option<&Preset> {
        self.default_name
            .as_deref()
            .and_then(|name| self.presets.iter().find(|preset| preset.name == name))
            .filter(|preset| preset.validate().is_ok())
    }

    fn read(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let mut library = match serde_json::from_slice(&std::fs::read(path)?)? {
            PresetFile::Library(library) => library,
            PresetFile::Legacy(presets) => Self {
                presets,
                default_name: None,
                default_builtin: None,
            },
        };
        for preset in &mut library.presets {
            for filter in &mut preset.filters {
                if (filter.name == "720p" && filter.graph == "scale=-2:720")
                    || (filter.name == "nuked-720p" && filter.graph == "scale=-2:720,hqdn3d=0:0:3:3,gradfun,unsharp")
                {
                    filter.graph = filter.graph.replacen("scale=-2:720", "scale=-1:720", 1);
                }
            }
        }
        Ok(library)
    }

    fn write(&self, path: &Path) -> Result<()> {
        use std::io::Write;
        let parent = path.parent().context("Invalid configuration directory.")?;
        std::fs::create_dir_all(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        file.write_all(&serde_json::to_vec_pretty(self)?)?;
        file.persist(path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_default_survives_reload_and_legacy_presets_are_preserved() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("presets.json");
        let preset = Preset {
            name: "My preset".into(),
            crfs: vec![20],
            ..Preset::default()
        };
        std::fs::write(&path, serde_json::to_vec(&[preset])?)?;

        let mut library = PresetLibrary::read(&path)?;
        assert_eq!(library.presets.len(), 1);
        assert_eq!(library.default_preset().name, Preset::default().name);
        library.default_name = Some("My preset".into());
        library.write(&path)?;

        let mut restored = PresetLibrary::read(&path)?;
        assert_eq!(restored.default_preset().crfs, vec![20]);
        restored.presets[0].crfs = vec![23];
        assert_eq!(restored.default_preset().crfs, vec![23]);
        restored.presets.clear();
        assert_eq!(restored.default_preset().name, Preset::default().name);
        Ok(())
    }

    #[test]
    fn built_in_default_survives_reload_alongside_a_custom_preset_with_the_same_name() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("presets.json");
        let library = PresetLibrary {
            presets: vec![Preset {
                name: "Seasonal".into(),
                crfs: vec![21],
                ..Preset::default()
            }],
            default_name: None,
            default_builtin: Some(BuiltinPreset::Seasonal),
        };
        library.write(&path)?;
        let restored = PresetLibrary::read(&path)?;
        assert_eq!(restored.default_preset().crfs, [15]);
        assert_eq!(restored.presets[0].crfs, [21]);
        Ok(())
    }
}
