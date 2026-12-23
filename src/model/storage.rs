use std::path::PathBuf;

use anyhow::{Context, Result};

use super::Preset;

fn preset_path() -> Result<PathBuf> {
    Ok(dirs::config_dir()
        .context("Configuration directory is unavailable.")?
        .join("AnimeThemes Encoder")
        .join("presets.json"))
}

pub fn load_presets() -> Result<Vec<Preset>> {
    let path = preset_path()?;
    if !path.exists() {
        return Ok(Vec::new());
    }
    let mut presets: Vec<Preset> = serde_json::from_slice(&std::fs::read(path)?)?;
    for preset in &mut presets {
        for filter in &mut preset.filters {
            if (filter.name == "720p" && filter.graph == "scale=-2:720")
                || (filter.name == "nuked-720p" && filter.graph == "scale=-2:720,hqdn3d=0:0:3:3,gradfun,unsharp")
            {
                filter.graph = filter.graph.replacen("scale=-2:720", "scale=-1:720", 1);
            }
        }
    }
    Ok(presets)
}

pub fn save_presets(presets: &[Preset]) -> Result<()> {
    use std::io::Write;
    let path = preset_path()?;
    let parent = path.parent().context("Invalid configuration directory.")?;
    std::fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(&serde_json::to_vec_pretty(presets)?)?;
    file.persist(path)?;
    Ok(())
}
