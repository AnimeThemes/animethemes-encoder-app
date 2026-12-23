use gpui_kit::component::IndexPath;
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState};

use super::*;

#[derive(Clone)]
pub(super) struct StreamOption {
    title: SharedString,
    index: u32,
}

impl SelectItem for StreamOption {
    type Value = u32;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &u32 {
        &self.index
    }
}

pub(super) type StreamSelector = Entity<SelectState<SearchableVec<StreamOption>>>;

pub(super) fn stream_selector(
    source: &Source,
    video: bool,
    window: &mut Window,
    cx: &mut Context<EncoderApp>,
) -> (StreamSelector, Subscription) {
    let items = if video {
        source.media.videos().collect::<Vec<_>>()
    } else {
        source.media.audios().collect::<Vec<_>>()
    }
    .into_iter()
    .map(|stream| StreamOption {
        title: stream.label().into(),
        index: stream.index,
    })
    .collect::<Vec<_>>();
    let selected = if video { source.video } else { source.audio };
    let initial = items.iter().position(|item| item.index == selected).map(IndexPath::new);
    let selector = cx.new(|cx| SelectState::new(SearchableVec::new(items), initial, window, cx));
    let subscription = cx.subscribe(
        &selector,
        move |this, selector, event: &SelectEvent<SearchableVec<StreamOption>>, cx| {
            let SelectEvent::Confirm(Some(index)) = event else {
                return;
            };
            if let Some(draft) = this.form.sources.iter_mut().find(|draft| {
                let state = if video {
                    &draft.video_selector
                } else {
                    &draft.audio_selector
                };
                state.entity_id() == selector.entity_id()
            }) {
                if video {
                    draft.source.video = *index;
                } else {
                    draft.source.audio = *index;
                }
                cx.notify();
            }
        },
    );
    (selector, subscription)
}

pub(super) fn stream_control(title: &'static str, selector: &StreamSelector) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .child(label(title))
        .child(Select::new(selector).w_full())
}
