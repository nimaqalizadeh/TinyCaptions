use serde::{Deserialize, Serialize};
use tinyasr::{Event, Word};

/// Tolerance when matching a formatted word back to the turn it was committed in.
const TURN_START_TOLERANCE_SECS: f32 = 0.01;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Speaker {
    Others,
    You,
}

impl Speaker {
    pub fn label(self) -> &'static str {
        match self {
            Speaker::Others => "Others",
            Speaker::You => "You",
        }
    }

    pub fn source_term(self) -> &'static str {
        match self {
            Speaker::Others => "Remote Source",
            Speaker::You => "Local Source",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptWord {
    pub text: String,
    pub start: f32,
    pub end: f32,
    pub join: bool,
}

impl From<&Word> for TranscriptWord {
    fn from(w: &Word) -> Self {
        Self {
            text: w.text.clone(),
            start: w.start,
            end: w.end,
            join: w.join,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptTurn {
    pub id: u64,
    pub speaker: Speaker,
    pub text: String,
    pub start: f32,
    pub end: f32,
    pub words: Vec<TranscriptWord>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptUpdatePayload {
    pub others_live: String,
    pub you_live: String,
    pub others_partial: String,
    pub you_partial: String,
    pub turns: Vec<TranscriptTurn>,
}

pub fn sort_turns_chronologically(turns: &mut [TranscriptTurn]) {
    turns.sort_by(|a, b| {
        a.start
            .total_cmp(&b.start)
            .then_with(|| a.end.total_cmp(&b.end))
            .then_with(|| a.id.cmp(&b.id))
    });
}

fn join_words(words: &[Word]) -> String {
    let mut out = String::new();
    for w in words {
        if !out.is_empty() && !w.join {
            out.push(' ');
        }
        out.push_str(&w.text);
    }
    out
}

/// Where one recognizer's output belongs in the Session. An Audio Source opened
/// mid-Session has its own recognizer whose clock restarts at zero.
#[derive(Debug, Clone, Copy)]
pub struct ChannelOrigin {
    pub speaker: Speaker,
    pub offset_secs: f32,
    first_turn_id: u64,
}

#[derive(Default)]
pub struct TranscriptState {
    last_turn_id: u64,
    turns: Vec<TranscriptTurn>,
    others_partial: String,
    you_partial: String,
}

impl TranscriptState {
    pub fn open_channel(&self, speaker: Speaker, offset_secs: f32) -> ChannelOrigin {
        ChannelOrigin {
            speaker,
            offset_secs,
            first_turn_id: self.last_turn_id + 1,
        }
    }

    pub fn turns(&self) -> &[TranscriptTurn] {
        &self.turns
    }

    fn partial(&self, speaker: Speaker) -> &str {
        match speaker {
            Speaker::Others => &self.others_partial,
            Speaker::You => &self.you_partial,
        }
    }

    fn partial_mut(&mut self, speaker: Speaker) -> &mut String {
        match speaker {
            Speaker::Others => &mut self.others_partial,
            Speaker::You => &mut self.you_partial,
        }
    }

    fn push_turn(&mut self, origin: ChannelOrigin, words: &[Word]) {
        let text = join_words(words);
        let (Some(first), Some(last)) = (words.first(), words.last()) else {
            return;
        };
        if text.trim().is_empty() {
            return;
        }
        self.last_turn_id += 1;
        self.turns.push(TranscriptTurn {
            id: self.last_turn_id,
            speaker: origin.speaker,
            text,
            start: first.start + origin.offset_secs,
            end: last.end + origin.offset_secs,
            words: words
                .iter()
                .map(|w| TranscriptWord {
                    start: w.start + origin.offset_secs,
                    end: w.end + origin.offset_secs,
                    ..TranscriptWord::from(w)
                })
                .collect(),
        });
    }

    /// Starts of this channel's turns that follow something the other speaker said.
    /// `turns` must be sorted chronologically.
    fn starts_after_reply(&self, origin: ChannelOrigin) -> Vec<f32> {
        let mut starts = Vec::new();
        let mut has_spoken = false;
        let mut replied = false;
        for turn in &self.turns {
            if turn.speaker != origin.speaker {
                replied = true;
            } else if turn.id >= origin.first_turn_id {
                if has_spoken && replied {
                    starts.push(turn.start);
                }
                has_spoken = true;
                replied = false;
            }
        }
        starts
    }

    /// Swaps a channel's turns for the paragraphs tinypar formatted from them.
    /// tinypar sees one speaker only, so a paragraph that runs across the other
    /// speaker's reply is split there to keep the conversation in order.
    fn replace_turns(&mut self, origin: ChannelOrigin, words: Vec<Word>) {
        let mut splits = self.starts_after_reply(origin).into_iter().peekable();
        self.turns
            .retain(|t| t.speaker != origin.speaker || t.id < origin.first_turn_id);

        let mut paragraph: Vec<Word> = Vec::new();
        for word in words {
            if word.text == "\n" || word.text == "\n\n" {
                self.push_turn(origin, &paragraph);
                paragraph.clear();
                continue;
            }
            let start = word.start + origin.offset_secs + TURN_START_TOLERANCE_SECS;
            let mut reached_split = false;
            while splits.next_if(|&split| start >= split).is_some() {
                reached_split = true;
            }
            if reached_split {
                self.push_turn(origin, &paragraph);
                paragraph.clear();
            }
            paragraph.push(word);
        }
        self.push_turn(origin, &paragraph);
    }

    /// Returns whether anything visible changed.
    pub fn apply_event(&mut self, origin: ChannelOrigin, event: Event) -> bool {
        match event {
            Event::Partial { mut open, tail } => {
                open.extend(tail);
                *self.partial_mut(origin.speaker) = join_words(&open);
                return true;
            }
            Event::Commit(words) if words.is_empty() => return false,
            Event::Commit(words) => self.push_turn(origin, &words),
            Event::Replace(words) => self.replace_turns(origin, words),
            Event::Eou { .. } => return false,
        }
        sort_turns_chronologically(&mut self.turns);
        self.partial_mut(origin.speaker).clear();
        true
    }

    fn live_text(&self, speaker: Speaker) -> String {
        let partial = self.partial(speaker);
        if !partial.is_empty() {
            return partial.to_string();
        }
        self.turns
            .iter()
            .rev()
            .find(|t| t.speaker == speaker)
            .map(|t| t.text.clone())
            .unwrap_or_default()
    }

    pub fn snapshot(&self) -> TranscriptUpdatePayload {
        TranscriptUpdatePayload {
            others_live: self.live_text(Speaker::Others),
            you_live: self.live_text(Speaker::You),
            others_partial: self.others_partial.clone(),
            you_partial: self.you_partial.clone(),
            turns: self.turns.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(items: &[(&str, f32)]) -> Vec<Word> {
        items
            .iter()
            .map(|&(text, start)| Word {
                text: text.into(),
                start,
                end: start + 0.3,
                join: false,
            })
            .collect()
    }

    fn conversation(state: &TranscriptState) -> Vec<(Speaker, &str)> {
        state
            .turns()
            .iter()
            .map(|t| (t.speaker, t.text.as_str()))
            .collect()
    }

    #[test]
    fn formatting_on_stop_keeps_a_reply_between_the_turns_it_answers() {
        let mut state = TranscriptState::default();
        let others = state.open_channel(Speaker::Others, 0.0);
        let you = state.open_channel(Speaker::You, 0.0);
        state.apply_event(others, Event::Commit(words(&[("hello", 1.0)])));
        state.apply_event(others, Event::Commit(words(&[("ready", 9.0)])));
        state.apply_event(you, Event::Commit(words(&[("yes", 14.0)])));
        state.apply_event(others, Event::Commit(words(&[("thanks", 18.0)])));

        state.apply_event(
            others,
            Event::Replace(words(&[("Hello.", 1.0), ("Ready?", 9.0), ("Thanks.", 18.0)])),
        );
        state.apply_event(you, Event::Replace(words(&[("Yes.", 14.0)])));

        assert_eq!(
            conversation(&state),
            vec![
                (Speaker::Others, "Hello. Ready?"),
                (Speaker::You, "Yes."),
                (Speaker::Others, "Thanks."),
            ]
        );
    }

    #[test]
    fn a_source_reopened_mid_session_continues_the_session_clock_and_keeps_earlier_turns() {
        let mut state = TranscriptState::default();
        let first = state.open_channel(Speaker::You, 0.0);
        state.apply_event(first, Event::Commit(words(&[("before", 2.0)])));
        let reopened = state.open_channel(Speaker::You, 60.0);
        state.apply_event(reopened, Event::Commit(words(&[("after", 1.0)])));
        state.apply_event(reopened, Event::Replace(words(&[("After.", 1.0)])));

        assert_eq!(
            conversation(&state),
            vec![(Speaker::You, "before"), (Speaker::You, "After.")]
        );
        assert_eq!(state.turns()[1].start, 61.0);
        assert_eq!(state.turns()[1].words[0].start, 61.0);
    }
}
