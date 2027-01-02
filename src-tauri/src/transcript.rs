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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayTurn {
    pub id: u64,
    pub speaker: Speaker,
    pub text: String,
    pub start: f32,
    pub end: f32,
}

impl From<&TranscriptTurn> for OverlayTurn {
    fn from(turn: &TranscriptTurn) -> Self {
        Self {
            id: turn.id,
            speaker: turn.speaker,
            text: turn.text.clone(),
            start: turn.start,
            end: turn.end,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptUpdatePayload {
    pub session_id: u64,
    pub revision: u64,
    pub removed_turn_ids: Vec<u64>,
    pub added_turns: Vec<OverlayTurn>,
    pub others_live: String,
    pub you_live: String,
    pub others_partial: String,
    pub you_partial: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptSnapshotPayload {
    pub session_id: u64,
    pub revision: u64,
    pub turns: Vec<OverlayTurn>,
    pub others_live: String,
    pub you_live: String,
    pub others_partial: String,
    pub you_partial: String,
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
    session_id: u64,
    revision: u64,
    last_turn_id: u64,
    turns: Vec<TranscriptTurn>,
    others_partial: String,
    you_partial: String,
}

impl TranscriptState {
    pub fn reset_for_session(&mut self, session_id: u64) -> TranscriptUpdatePayload {
        self.session_id = session_id;
        self.revision = 0;
        self.last_turn_id = 0;
        self.turns.clear();
        self.others_partial.clear();
        self.you_partial.clear();
        TranscriptUpdatePayload {
            session_id,
            revision: 0,
            ..Default::default()
        }
    }

    pub fn session_id(&self) -> u64 {
        self.session_id
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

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

    fn push_turn(&mut self, origin: ChannelOrigin, words: &[Word]) -> Option<OverlayTurn> {
        let text = join_words(words);
        let (Some(first), Some(last)) = (words.first(), words.last()) else {
            return None;
        };
        if text.trim().is_empty() {
            return None;
        }
        self.last_turn_id += 1;
        let turn = TranscriptTurn {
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
        };
        let overlay = OverlayTurn::from(&turn);
        self.turns.push(turn);
        Some(overlay)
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
    fn replace_turns(
        &mut self,
        origin: ChannelOrigin,
        words: Vec<Word>,
    ) -> (Vec<u64>, Vec<OverlayTurn>) {
        let mut splits = self.starts_after_reply(origin).into_iter().peekable();
        let mut removed = Vec::new();
        self.turns.retain(|t| {
            let keep = t.speaker != origin.speaker || t.id < origin.first_turn_id;
            if !keep {
                removed.push(t.id);
            }
            keep
        });

        let mut added = Vec::new();
        let mut paragraph: Vec<Word> = Vec::new();
        for word in words {
            if word.text == "\n" || word.text == "\n\n" {
                if let Some(turn) = self.push_turn(origin, &paragraph) {
                    added.push(turn);
                }
                paragraph.clear();
                continue;
            }
            let start = word.start + origin.offset_secs + TURN_START_TOLERANCE_SECS;
            let mut reached_split = false;
            while splits.next_if(|&split| start >= split).is_some() {
                reached_split = true;
            }
            if reached_split {
                if let Some(turn) = self.push_turn(origin, &paragraph) {
                    added.push(turn);
                }
                paragraph.clear();
            }
            paragraph.push(word);
        }
        if let Some(turn) = self.push_turn(origin, &paragraph) {
            added.push(turn);
        }
        (removed, added)
    }

    fn apply_event_into_delta(
        &mut self,
        origin: ChannelOrigin,
        event: Event,
        removed_turn_ids: &mut Vec<u64>,
        added_turns: &mut Vec<OverlayTurn>,
    ) -> bool {
        match event {
            Event::Partial { mut open, tail } => {
                open.extend(tail);
                let next_partial = join_words(&open);
                let slot = self.partial_mut(origin.speaker);
                if *slot == next_partial {
                    return false;
                }
                *slot = next_partial;
                return true;
            }
            Event::Commit(words) if words.is_empty() => return false,
            Event::Commit(words) => {
                let added = self.push_turn(origin, &words);
                let had_partial = !self.partial(origin.speaker).is_empty();
                self.partial_mut(origin.speaker).clear();
                if let Some(turn) = added {
                    added_turns.push(turn);
                    sort_turns_chronologically(&mut self.turns);
                    return true;
                }
                return had_partial;
            }
            Event::Replace(words) => {
                let (removed, added) = self.replace_turns(origin, words);
                let had_partial = !self.partial(origin.speaker).is_empty();
                self.partial_mut(origin.speaker).clear();
                let mut mutated_turns = !removed.is_empty() || !added.is_empty();
                for id in removed {
                    if let Some(pos) = added_turns.iter().position(|t| t.id == id) {
                        added_turns.remove(pos);
                    } else {
                        removed_turn_ids.push(id);
                    }
                }
                added_turns.extend(added);
                if mutated_turns {
                    sort_turns_chronologically(&mut self.turns);
                } else {
                    mutated_turns = had_partial;
                }
                return mutated_turns;
            }
            Event::Eou { .. } => return false,
        }
    }

    /// Returns whether anything visible changed.
    pub fn apply_event(&mut self, origin: ChannelOrigin, event: Event) -> bool {
        let mut removed = Vec::new();
        let mut added = Vec::new();
        let changed = self.apply_event_into_delta(origin, event, &mut removed, &mut added);
        if changed {
            self.revision += 1;
        }
        changed
    }

    /// Applies a batch of recognizer events and returns the single incremental
    /// update describing everything that changed, if anything visible changed.
    pub fn apply_events(
        &mut self,
        origin: ChannelOrigin,
        events: impl IntoIterator<Item = Event>,
    ) -> Option<TranscriptUpdatePayload> {
        let mut removed_turn_ids = Vec::new();
        let mut added_turns = Vec::new();
        let mut changed = false;
        for event in events {
            if self.apply_event_into_delta(origin, event, &mut removed_turn_ids, &mut added_turns) {
                changed = true;
            }
        }
        if !changed {
            return None;
        }
        self.revision += 1;
        Some(TranscriptUpdatePayload {
            session_id: self.session_id,
            revision: self.revision,
            removed_turn_ids,
            added_turns,
            others_live: self.live_text(Speaker::Others),
            you_live: self.live_text(Speaker::You),
            others_partial: self.others_partial.clone(),
            you_partial: self.you_partial.clone(),
        })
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

    pub fn snapshot(&self) -> TranscriptSnapshotPayload {
        TranscriptSnapshotPayload {
            session_id: self.session_id,
            revision: self.revision,
            turns: self.turns.iter().map(OverlayTurn::from).collect(),
            others_live: self.live_text(Speaker::Others),
            you_live: self.live_text(Speaker::You),
            others_partial: self.others_partial.clone(),
            you_partial: self.you_partial.clone(),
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

    fn replay_update(state: &mut TranscriptSnapshotPayload, update: &TranscriptUpdatePayload) {
        if update.session_id > state.session_id && update.revision == 0 {
            state.session_id = update.session_id;
            state.revision = 0;
            state.turns.clear();
        } else {
            assert_eq!(update.session_id, state.session_id);
            assert_eq!(update.revision, state.revision + 1);
            state.revision = update.revision;
        }
        if !update.removed_turn_ids.is_empty() {
            state
                .turns
                .retain(|t| !update.removed_turn_ids.contains(&t.id));
        }
        state.turns.extend(update.added_turns.iter().cloned());
        state.turns.sort_by(|a, b| {
            a.start
                .total_cmp(&b.start)
                .then_with(|| a.end.total_cmp(&b.end))
                .then_with(|| a.id.cmp(&b.id))
        });
        state.others_live = update.others_live.clone();
        state.you_live = update.you_live.clone();
        state.others_partial = update.others_partial.clone();
        state.you_partial = update.you_partial.clone();
    }

    #[test]
    fn incremental_updates_increment_revision_and_omit_word_timings() {
        let mut state = TranscriptState::default();
        let initial = state.reset_for_session(1);
        assert_eq!(initial.session_id, 1);
        assert_eq!(initial.revision, 0);
        assert!(initial.removed_turn_ids.is_empty());
        assert!(initial.added_turns.is_empty());

        let others = state.open_channel(Speaker::Others, 0.0);

        let partial = state
            .apply_events(
                others,
                vec![Event::Partial {
                    open: words(&[("hello", 1.0)]),
                    tail: Vec::new(),
                }],
            )
            .expect("partial should emit update");
        assert_eq!(partial.session_id, 1);
        assert_eq!(partial.revision, 1);
        assert!(partial.removed_turn_ids.is_empty());
        assert!(partial.added_turns.is_empty());
        assert_eq!(partial.others_partial, "hello");
        assert_eq!(partial.others_live, "hello");

        // EOU alone emits nothing and does not bump revision
        assert!(state
            .apply_events(others, vec![Event::Eou { at: 1.0, p: 0.9 }])
            .is_none());

        let committed = state
            .apply_events(others, vec![Event::Commit(words(&[("hello", 1.0)]))])
            .expect("commit should emit update");
        assert_eq!(committed.session_id, 1);
        assert_eq!(committed.revision, 2);
        assert!(committed.removed_turn_ids.is_empty());
        assert_eq!(committed.added_turns.len(), 1);
        assert_eq!(committed.added_turns[0].text, "hello");
        assert_eq!(committed.others_partial, "");
        assert_eq!(committed.others_live, "hello");

        // Serialized payloads must omit word timings
        let update_json = serde_json::to_string(&committed).unwrap();
        assert!(!update_json.contains("\"words\""));
        assert!(update_json.contains("\"sessionId\":1"));
        assert!(update_json.contains("\"revision\":2"));

        let snap_json = serde_json::to_string(&state.snapshot()).unwrap();
        assert!(!snap_json.contains("\"words\""));
        assert!(snap_json.contains("\"sessionId\":1"));
        assert!(snap_json.contains("\"revision\":2"));
    }

    #[test]
    fn batch_commit_then_replace_omits_unseen_turn_from_removed_ids() {
        let mut state = TranscriptState::default();
        let initial = state.reset_for_session(1);
        let others = state.open_channel(Speaker::Others, 0.0);

        let u1 = state
            .apply_events(others, vec![Event::Commit(words(&[("first", 1.0)]))])
            .unwrap();
        let first_id = u1.added_turns[0].id;

        let u2 = state
            .apply_events(
                others,
                vec![
                    Event::Commit(words(&[("second", 2.0)])),
                    Event::Replace(words(&[("First.", 1.0), ("Second.", 2.0)])),
                ],
            )
            .unwrap();

        assert_eq!(u2.removed_turn_ids, vec![first_id]);
        assert_eq!(u2.added_turns.len(), 1);
        assert_eq!(u2.added_turns[0].text, "First. Second.");

        let mut replayed = TranscriptSnapshotPayload::default();
        replay_update(&mut replayed, &initial);
        replay_update(&mut replayed, &u1);
        replay_update(&mut replayed, &u2);
        assert_eq!(replayed, state.snapshot());
    }

    #[test]
    fn replaying_all_updates_and_mid_session_snapshot_matches_final_snapshot() {
        let mut state = TranscriptState::default();
        let mut updates = vec![state.reset_for_session(7)];
        let others = state.open_channel(Speaker::Others, 0.0);
        let you1 = state.open_channel(Speaker::You, 0.0);

        if let Some(u) = state.apply_events(others, vec![Event::Commit(words(&[("hi", 1.0)]))]) {
            updates.push(u);
        }
        if let Some(u) = state.apply_events(you1, vec![Event::Commit(words(&[("hey", 2.0)]))]) {
            updates.push(u);
        }

        let mid_snapshot = state.snapshot();
        let mid_index = updates.len();

        let you2 = state.open_channel(Speaker::You, 30.0);
        if let Some(u) = state.apply_events(you2, vec![Event::Commit(words(&[("back", 1.0)]))]) {
            updates.push(u);
        }
        if let Some(u) = state.apply_events(others, vec![Event::Replace(words(&[("Hi.", 1.0)]))]) {
            updates.push(u);
        }
        if let Some(u) = state.apply_events(you2, vec![Event::Replace(words(&[("Back.", 1.0)]))]) {
            updates.push(u);
        }

        let final_snapshot = state.snapshot();

        // Replay from beginning
        let mut from_start = TranscriptSnapshotPayload::default();
        for u in &updates {
            replay_update(&mut from_start, u);
        }
        assert_eq!(from_start, final_snapshot);

        // Replay from mid-session snapshot
        let mut from_mid = mid_snapshot;
        for u in &updates[mid_index..] {
            replay_update(&mut from_mid, u);
        }
        assert_eq!(from_mid, final_snapshot);
    }
}
