/// Shortest editable region, in seconds.
pub const MIN_AUDIO_REGION: f64 = 0.01;

/// Regions this close to the edge of a sequence reach it.
const EDGE: f64 = 0.0005;
const SMALL_FRAMES: &str = "asetnsamples=n=128:p=0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioEffect {
    FadeIn,
    FadeOut,
    Mute,
}

impl AudioEffect {
    pub const ALL: [Self; 3] = [Self::FadeIn, Self::FadeOut, Self::Mute];

    pub fn label(self) -> &'static str {
        match self {
            Self::FadeIn => "Fade in",
            Self::FadeOut => "Fade out",
            Self::Mute => "Mute",
        }
    }
}

/// Volume change limited to a part of the source. Times are relative to the
/// source, so a region stays on the same audio when its sequence is trimmed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioRegion {
    pub effect: AudioEffect,
    pub start: f64,
    pub end: f64,
}

impl AudioRegion {
    /// Matches the FFmpeg curves written by [`audio_region_filters`].
    pub fn gain(&self, time: f64) -> f64 {
        if time < self.start || time >= self.end {
            return 1.;
        }
        let progress = (time - self.start) / (self.end - self.start);
        match self.effect {
            AudioEffect::FadeIn => (-11.512925464970227 * (1. - progress)).exp(),
            AudioEffect::FadeOut => 1. - progress,
            AudioEffect::Mute => 0.,
        }
    }

    /// The part inside a sequence. A partially included fade is shortened.
    pub fn clip(&self, start: f64, end: f64) -> Option<Self> {
        let region = Self {
            start: self.start.max(start),
            end: self.end.min(end),
            ..*self
        };
        (region.end - region.start > 0.0005).then_some(region)
    }
}

pub fn clip_audio_regions(regions: &[AudioRegion], start: f64, end: f64) -> Vec<AudioRegion> {
    regions.iter().filter_map(|region| region.clip(start, end)).collect()
}

pub fn audio_gain(regions: &[AudioRegion], time: f64) -> f64 {
    regions.iter().map(|region| region.gain(time)).product()
}

/// Adds a region and returns its index. Regions are kept sorted and never
/// overlap, so existing ones give way to the new region.
pub fn place_audio_region(regions: &mut Vec<AudioRegion>, region: AudioRegion) -> usize {
    let mut placed = Vec::with_capacity(regions.len() + 2);
    for existing in regions.drain(..) {
        if existing.end <= region.start || existing.start >= region.end {
            placed.push(existing);
            continue;
        }
        let left = AudioRegion {
            end: region.start,
            ..existing
        };
        let right = AudioRegion {
            start: region.end,
            ..existing
        };
        // When a fade is cut in the middle, keep the side next to normal volume.
        let has_left = left.end - left.start >= MIN_AUDIO_REGION;
        let has_right = right.end - right.start >= MIN_AUDIO_REGION;
        if has_left && !(has_right && existing.effect == AudioEffect::FadeIn) {
            placed.push(left);
        }
        if has_right && !(has_left && existing.effect == AudioEffect::FadeOut) {
            placed.push(right);
        }
    }
    let index = placed
        .iter()
        .position(|other| other.start >= region.end)
        .unwrap_or(placed.len());
    placed.insert(index, region);
    *regions = placed;
    index
}

fn seconds(time: f64) -> String {
    let text = format!("{:.6}", time.max(0.));
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// FFmpeg filters for the regions inside a sequence. `origin` is the source time
/// at which the filter clock is zero.
pub fn audio_region_filters(regions: &[AudioRegion], start: f64, end: f64, origin: f64) -> Vec<String> {
    let mut timeline = false;
    let mut filters = Vec::new();
    for region in clip_audio_regions(regions, start, end) {
        let from = seconds(region.start - origin);
        let to = seconds(region.end - origin);
        let duration = seconds(region.end - region.start);
        // afade also silences everything before a fade in and after a fade out.
        // Limit it to the region unless it is at the edge of the sequence.
        let mut bounded = |edge: bool| {
            if edge {
                String::new()
            } else {
                timeline = true;
                format!(":enable='between(t,{from},{to})'")
            }
        };
        filters.push(match region.effect {
            AudioEffect::FadeIn => {
                let enable = bounded(region.start <= start + EDGE);
                let offset = if from == "0" {
                    String::new()
                } else {
                    format!("st={from}:")
                };
                format!("afade={offset}d={duration}:curve=exp{enable}")
            }
            AudioEffect::FadeOut => {
                let enable = bounded(region.end >= end - EDGE);
                format!("afade=t=out:st={from}:d={duration}{enable}")
            }
            AudioEffect::Mute => {
                timeline = true;
                format!("volume=enable='between(t,{from},{to})':volume=0")
            }
        });
    }
    if timeline {
        // Timeline conditions are evaluated once per audio frame. Small frames
        // keep the boundaries accurate to a few milliseconds.
        filters.insert(0, SMALL_FRAMES.into());
    }
    filters
}

/// Turns the leading filters of an existing command back into editable regions.
/// Returns the regions and the remaining filters. Anything a region cannot
/// represent exactly is left as a filter.
pub fn take_audio_regions(graph: &str, start: f64, end: f64, origin: f64) -> (Vec<AudioRegion>, String) {
    let filters = super::split_filters(graph);
    let mut regions: Vec<AudioRegion> = Vec::new();
    let mut used = 0;
    for filter in &filters {
        if filter == SMALL_FRAMES {
            used += 1;
            continue;
        }
        let Some(region) = parse_region(filter, start, end, origin) else {
            break;
        };
        let overlaps = regions
            .iter()
            .any(|other| other.start + EDGE < region.end && region.start + EDGE < other.end);
        if overlaps {
            break;
        }
        regions.push(region);
        used += 1;
    }
    if regions.is_empty() {
        return (regions, graph.to_owned());
    }
    regions.sort_by(|a, b| a.start.total_cmp(&b.start));
    (regions, filters[used..].join(","))
}

fn parse_region(filter: &str, start: f64, end: f64, origin: f64) -> Option<AudioRegion> {
    let (name, options) = filter.split_once('=')?;
    let options = options
        .split(':')
        .map(|option| option.split_once('='))
        .collect::<Option<Vec<_>>>()?;
    let option = |names: &[&str]| {
        options
            .iter()
            .find(|(key, _)| names.contains(key))
            .map(|(_, value)| *value)
    };
    let between = |value: &str| -> Option<(f64, f64)> {
        let (from, to) = value
            .trim_matches('\'')
            .strip_prefix("between(t,")?
            .strip_suffix(')')?
            .split_once(',')?;
        Some((from.trim().parse().ok()?, to.trim().parse().ok()?))
    };
    let known = |names: &[&str]| options.iter().all(|(key, _)| names.contains(key));
    let enable = match option(&["enable"]) {
        Some(value) => Some(between(value)?),
        None => None,
    };
    let (effect, from, to) = match name {
        "volume" if known(&["enable", "volume"]) && option(&["volume"]) == Some("0") => {
            let (from, to) = enable?;
            (AudioEffect::Mute, from, to)
        }
        "afade" if known(&["t", "type", "st", "start_time", "d", "duration", "curve", "enable"]) => {
            let from: f64 = option(&["st", "start_time"]).unwrap_or("0").parse().ok()?;
            let to = from + option(&["d", "duration"])?.parse::<f64>().ok()?;
            let curve = option(&["curve"]).unwrap_or("tri");
            let (effect, at_edge) = match (option(&["t", "type"]).unwrap_or("in"), curve) {
                ("in", "exp") => (AudioEffect::FadeIn, (from + origin - start).abs() < EDGE),
                ("out", "tri") => (AudioEffect::FadeOut, (to + origin - end).abs() < EDGE),
                _ => return None,
            };
            let bounded = enable.is_some_and(|range| (range.0 - from).abs() < EDGE && (range.1 - to).abs() < EDGE);
            if !(bounded || enable.is_none() && at_edge) {
                return None;
            }
            (effect, from, to)
        }
        _ => return None,
    };
    let region = AudioRegion {
        effect,
        start: from + origin,
        end: to + origin,
    };
    let inside = region.start >= start - EDGE && region.end <= end + EDGE;
    (inside && region.end - region.start >= MIN_AUDIO_REGION).then_some(region)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(effect: AudioEffect, start: f64, end: f64) -> AudioRegion {
        AudioRegion { effect, start, end }
    }

    #[test]
    fn placing_a_region_replaces_the_overlap() {
        let mut regions = vec![region(AudioEffect::FadeOut, 1., 3.), region(AudioEffect::Mute, 4., 10.)];
        let index = place_audio_region(&mut regions, region(AudioEffect::FadeIn, 2., 5.));
        assert_eq!(index, 1);
        assert_eq!(
            regions,
            [
                region(AudioEffect::FadeOut, 1., 2.),
                region(AudioEffect::FadeIn, 2., 5.),
                region(AudioEffect::Mute, 5., 10.),
            ]
        );
        place_audio_region(&mut regions, region(AudioEffect::FadeIn, 6., 7.));
        assert_eq!(regions[2], region(AudioEffect::Mute, 5., 6.));
        assert_eq!(regions[4], region(AudioEffect::Mute, 7., 10.));
        place_audio_region(&mut regions, region(AudioEffect::Mute, 0., 20.));
        assert_eq!(regions, [region(AudioEffect::Mute, 0., 20.)]);
    }

    #[test]
    fn edge_fades_match_the_batch_encoder_filters() {
        let regions = [
            region(AudioEffect::FadeIn, 10., 10.5),
            region(AudioEffect::FadeOut, 99., 100.),
        ];
        assert_eq!(
            audio_region_filters(&regions, 10., 100., 10.),
            ["afade=d=0.5:curve=exp", "afade=t=out:st=89:d=1"]
        );
    }

    #[test]
    fn inner_regions_are_bounded_and_clipped_to_the_sequence() {
        let regions = [
            region(AudioEffect::Mute, 1., 11.),
            region(AudioEffect::FadeOut, 20., 21.),
            region(AudioEffect::Mute, 40., 50.),
        ];
        assert_eq!(
            audio_region_filters(&regions, 10., 30., 10.),
            [
                "asetnsamples=n=128:p=0",
                "volume=enable='between(t,0,1)':volume=0",
                "afade=t=out:st=10:d=1:enable='between(t,10,11)'",
            ]
        );
        assert!(audio_region_filters(&regions, 60., 90., 60.).is_empty());
    }

    #[test]
    fn regions_are_recovered_from_commands() {
        let regions = [
            region(AudioEffect::FadeIn, 10.01, 10.51),
            region(AudioEffect::Mute, 20., 21.25),
            region(AudioEffect::FadeOut, 30., 31.),
            region(AudioEffect::FadeOut, 98.7, 99.7),
        ];
        // Input seeking and M2TS output seeking use different clocks.
        for origin in [10.01, 0.] {
            let mut graph = audio_region_filters(&regions, 10.01, 99.7, origin);
            graph.push("acompressor=ratio=2".into());
            let graph = graph.join(",");
            let (parsed, rest) = take_audio_regions(&graph, 10.01, 99.7, origin);
            assert_eq!(rest, "acompressor=ratio=2");
            assert_eq!(parsed.len(), regions.len());
            for (parsed, region) in parsed.iter().zip(&regions) {
                assert_eq!(parsed.effect, region.effect);
                assert!((parsed.start - region.start).abs() < 0.00001);
                assert!((parsed.end - region.end).abs() < 0.00001);
            }
            let mut again = audio_region_filters(&parsed, 10.01, 99.7, origin);
            again.push(rest);
            assert_eq!(again.join(","), graph);
        }
    }

    #[test]
    fn filters_regions_cannot_represent_are_kept() {
        for graph in [
            // Silences the rest of the sequence.
            "afade=t=out:st=5:d=1",
            "afade=d=0.5",
            "afade=t=out:st=89:d=1:curve=exp",
            "volume=0.5",
            "volume=enable='between(t,0,1)':volume=0.5",
            "volume=enable='gte(t,1)':volume=0",
            "acompressor=ratio=2,volume=enable='between(t,0,1)':volume=0",
        ] {
            assert_eq!(
                take_audio_regions(graph, 10., 100., 10.),
                (Vec::new(), graph.to_owned())
            );
        }
    }

    #[test]
    fn gain_only_changes_inside_the_region() {
        let regions = [region(AudioEffect::FadeOut, 2., 4.)];
        assert_eq!(audio_gain(&regions, 1.9), 1.);
        assert_eq!(audio_gain(&regions, 3.), 0.5);
        assert_eq!(audio_gain(&regions, 4.), 1.);
    }
}
