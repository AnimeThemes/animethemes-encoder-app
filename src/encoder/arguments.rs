use std::ffi::{OsStr, OsString};
use std::path::Path;

use super::pipeline::join_filter;
use crate::model::{Encode, Mode, command_time, video_region_filters};

pub(super) fn args(values: &[&str]) -> Vec<OsString> {
    values.iter().map(OsString::from).collect()
}

pub(super) fn pair(arguments: &mut Vec<OsString>, option: &str, value: impl AsRef<OsStr>) {
    arguments.push(option.into());
    arguments.push(value.as_ref().to_owned());
}

pub(super) fn input_args(encode: &Encode) -> Vec<OsString> {
    let mut arguments = Vec::new();
    // Both options stay on the same side of the input. FFmpeg would otherwise
    // count -to from the start of the sequence.
    let mut range = Vec::new();
    pair(&mut range, "-ss", command_time(encode.start));
    pair(&mut range, "-to", command_time(encode.end));
    if encode.source.seeks_output() {
        pair(&mut arguments, "-i", &encode.source.path);
        arguments.extend(range);
    } else {
        arguments.extend(range);
        pair(&mut arguments, "-i", &encode.source.path);
    }
    arguments
}

fn color_args(encode: &Encode) -> Vec<OsString> {
    let stream = encode.source.media.videos().find(|s| s.index == encode.source.video);
    let definitions = [
        ("bt709", "bt709", "bt709"),
        ("smpte170m", "smpte170m", "smpte170m"),
        ("bt470bg", "bt470bg", "gamma28"),
    ];
    let height = stream.and_then(|s| s.height).unwrap_or(0);
    let inferred = if height >= 720 {
        definitions[0]
    } else if height >= 576 {
        definitions[2]
    } else {
        definitions[1]
    };
    let (space, primaries, transfer) = definitions
        .into_iter()
        .find(|(space, primaries, transfer)| {
            stream.is_some_and(|s| {
                s.color_space.as_deref() == Some(*space)
                    || s.color_primaries.as_deref() == Some(*primaries)
                    || s.color_transfer.as_deref() == Some(*transfer)
            })
        })
        .unwrap_or(inferred);
    args(&[
        "-colorspace",
        space,
        "-color_primaries",
        primaries,
        "-color_trc",
        transfer,
    ])
}

pub(super) fn video_args(encode: &Encode, pass: u32, log: &Path) -> Vec<OsString> {
    let mut arguments = input_args(encode);
    pair(&mut arguments, "-map", format!("0:{}", encode.source.video));
    arguments.extend(args(&["-c:v", "libvpx-vp9"]));
    match encode.mode {
        Mode::Vbr => {
            pair(&mut arguments, "-crf", encode.crf.to_string());
            arguments.extend(args(&["-b:v", "0"]));
        }
        Mode::Cbr => {
            pair(&mut arguments, "-b:v", format!("{}k", encode.bitrate));
            pair(&mut arguments, "-maxrate", format!("{}k", encode.max_bitrate));
            arguments.extend(args(&["-bufsize", "6000k"]));
        }
        Mode::Cq => {
            pair(&mut arguments, "-crf", encode.crf.to_string());
            pair(&mut arguments, "-b:v", format!("{}k", encode.bitrate));
        }
    }
    pair(&mut arguments, "-pass", pass.to_string());
    pair(&mut arguments, "-passlogfile", log);
    pair(&mut arguments, "-cpu-used", if pass == 1 { "4" } else { "0" });
    let interval = if encode.duration() < 60.0 {
        96
    } else if encode.duration() < 120.0 {
        120
    } else {
        240
    };
    pair(&mut arguments, "-g", interval.to_string());
    pair(&mut arguments, "-threads", encode.threads.to_string());
    let regions = video_region_filters(
        &encode.video_regions,
        encode.start,
        encode.end,
        encode.source.filter_origin(encode.start),
    );
    let graph = join_filter(&regions, &encode.filter.graph);
    if !graph.is_empty() {
        pair(&mut arguments, "-vf", graph);
    }
    arguments.extend(args(&[
        "-tile-columns",
        "6",
        "-frame-parallel",
        "0",
        "-auto-alt-ref",
        "1",
        "-lag-in-frames",
        "25",
        "-row-mt",
        "1",
        "-pix_fmt",
        "yuv420p",
    ]));
    arguments.extend(color_args(encode));
    arguments.extend(args(&[
        "-map_metadata",
        "-1",
        "-map_metadata:s:v",
        "-1",
        "-map_metadata:s:a",
        "-1",
        "-map_chapters",
        "-1",
        "-sn",
        "-dn",
    ]));
    arguments
}
