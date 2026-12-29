use super::preset::STANDARD_VIDEO_FILTERS;
use super::split_filters;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoEffect {
    Hd720,
    Nuked720,
    Nuked,
    LightDenoise,
    HeavyDenoise,
    Unsharp,
    Grayscale,
    Blur,
    Sharpen,
    FlipHorizontal,
    Invert,
}

impl VideoEffect {
    pub const STANDARD: [Self; 6] = [
        Self::Hd720,
        Self::Nuked720,
        Self::Nuked,
        Self::LightDenoise,
        Self::HeavyDenoise,
        Self::Unsharp,
    ];
    const LEGACY: [Self; 5] = [
        Self::Grayscale,
        Self::Blur,
        Self::Sharpen,
        Self::FlipHorizontal,
        Self::Invert,
    ];
    const LEGACY_FILTERS: [(&'static str, &'static str); 5] = [
        ("Grayscale", "hue=s=0"),
        ("Blur", "boxblur=luma_radius=4:luma_power=2"),
        ("Sharpen", "unsharp"),
        ("Flip horizontally", "hflip"),
        ("Invert colors", "negate"),
    ];

    fn definition(self) -> (&'static str, &'static str) {
        let index = self as usize;
        STANDARD_VIDEO_FILTERS
            .get(index + 1)
            .copied()
            .unwrap_or_else(|| Self::LEGACY_FILTERS[index - Self::STANDARD.len()])
    }

    pub fn label(self) -> &'static str {
        self.definition().0
    }

    fn filter(self) -> &'static str {
        self.definition().1
    }
}

/// An effect on a half-open range of source timestamps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VideoRegion {
    pub effect: VideoEffect,
    pub start: f64,
    pub end: f64,
}

impl VideoRegion {
    pub fn clip(&self, start: f64, end: f64) -> Option<Self> {
        let start = self.start.max(start);
        let end = self.end.min(end);
        (end > start).then_some(Self { start, end, ..*self })
    }
}

const MARKER: &str = "null@animethemes_video_region_";
const LEGACY_INSTANCE: &str = "@animethemes_region_";

fn timed_filter(effect: VideoEffect, index: usize, from: u64, to: u64) -> String {
    let graph = effect.filter();
    let (from, to) = (from as f64 / 1_000_000., to as f64 / 1_000_000.);
    let enable = format!("gte(t,{from:.6})*lt(t,{to:.6})");

    if graph.starts_with("scale=") {
        // Process the effect at 720p, then match the original raster before
        // blending. The encoder always gets the same frame dimensions.
        format!(
            "split=3[original{index}][reference{index}][effect{index}];\
             [effect{index}]{graph}[small{index}];\
             [small{index}][reference{index}]scale=rw:rh[scaled{index}];\
             [original{index}][scaled{index}]blend=all_mode=normal:all_opacity=0:enable='{enable}'"
        )
    } else {
        split_filters(graph)
            .iter()
            .map(|filter| {
                let separator = if filter.contains('=') { ":" } else { "=" };
                format!("{filter}{separator}enable='{enable}'")
            })
            .collect::<Vec<_>>()
            .join(",")
    }
}

/// Emit region filters using the same clock as FFmpeg's seek.
pub fn video_region_filters(regions: &[VideoRegion], start: f64, end: f64, origin: f64) -> String {
    let micros = |time: f64| ((time - origin).max(0.) * 1_000_000.).round() as u64;
    regions
        .iter()
        .filter_map(|region| region.clip(start, end))
        .map(|region| (region.effect, micros(region.start), micros(region.end)))
        .filter(|(_, from, to)| from < to)
        .enumerate()
        .map(|(index, (effect, from, to))| {
            let id = effect as usize;
            let graph = timed_filter(effect, index, from, to);
            format!("{MARKER}{id}_{from}_{to},{graph}")
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// Recover app-generated regions without changing sequence-wide custom filters.
pub fn take_video_regions(graph: &str, origin: f64) -> (Vec<VideoRegion>, String) {
    let mut remaining = graph;
    let mut regions = Vec::new();
    while let Some((marker, filters)) = remaining.split_once(',') {
        let Some((effect, from, to)) = parse_marker(marker) else {
            break;
        };
        let expected = timed_filter(effect, regions.len(), from, to);
        let Some(rest) = filters.strip_prefix(&expected) else {
            break;
        };
        if !rest.is_empty() && !rest.starts_with(',') {
            break;
        }
        regions.push(VideoRegion {
            effect,
            start: from as f64 / 1_000_000. + origin,
            end: to as f64 / 1_000_000. + origin,
        });
        remaining = rest.strip_prefix(',').unwrap_or(rest);
    }
    if !regions.is_empty() {
        return (regions, remaining.to_owned());
    }

    let filters = split_filters(graph);
    let regions: Vec<_> = filters
        .iter()
        .map_while(|filter| parse_legacy(filter, origin))
        .collect();
    if regions.is_empty() {
        (regions, graph.to_owned())
    } else {
        let remaining = filters[regions.len()..].join(",");
        (regions, remaining)
    }
}

fn parse_marker(marker: &str) -> Option<(VideoEffect, u64, u64)> {
    let mut parts = marker.strip_prefix(MARKER)?.split('_');
    let index = parts.next()?.parse::<usize>().ok()?;
    let effect = VideoEffect::STANDARD
        .into_iter()
        .chain(VideoEffect::LEGACY)
        .nth(index)?;
    let from = parts.next()?.parse().ok()?;
    let to = parts.next()?.parse().ok()?;
    (from < to && parts.next().is_none()).then_some((effect, from, to))
}

fn parse_legacy(filter: &str, origin: f64) -> Option<VideoRegion> {
    let (name, rest) = filter.split_once(LEGACY_INSTANCE)?;
    let (index, arguments) = rest.split_once('=')?;
    index.parse::<usize>().ok()?;
    let (options, range) = arguments.split_once("enable='gte(t,")?;
    let options = options.trim_end_matches(':');
    let expected = if options.is_empty() {
        name.to_owned()
    } else {
        format!("{name}={options}")
    };
    let effect = VideoEffect::LEGACY
        .into_iter()
        .find(|effect| effect.filter() == expected)?;
    let (start, end) = range.strip_suffix(")'")?.split_once(")*lt(t,")?;
    let start = start.parse::<f64>().ok()? + origin;
    let end = end.parse::<f64>().ok()? + origin;
    (start.is_finite() && end.is_finite() && end > start).then_some(VideoRegion { effect, start, end })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_and_recovers_regions_without_touching_custom_filters() {
        let regions = [
            VideoRegion {
                effect: VideoEffect::Nuked720,
                start: 9.,
                end: 12.,
            },
            VideoRegion {
                effect: VideoEffect::LightDenoise,
                start: 11.,
                end: 15.,
            },
        ];
        let custom = "negate=enable='gte(t,1)',scale=-1:720";
        for origin in [0., 10.] {
            let region_graph = video_region_filters(&regions, 10., 13., origin);
            let (parsed, remaining) = take_video_regions(&format!("{region_graph},{custom}"), origin);
            assert_eq!(
                parsed,
                [regions[0].clip(10., 13.).unwrap(), regions[1].clip(10., 13.).unwrap()]
            );
            assert_eq!(remaining, custom);
        }
        assert_eq!(take_video_regions(custom, 0.), (Vec::new(), custom.into()));
        let legacy = "hue@animethemes_region_0=s=0:enable='gte(t,1.000000)*lt(t,2.000000)'";
        assert_eq!(
            take_video_regions(legacy, 0.).0,
            [VideoRegion {
                effect: VideoEffect::Grayscale,
                start: 1.,
                end: 2.
            }]
        );
    }
}
