//! Finding takes in the open folder.
//!
//! One query, matched against what a take already carries: its file name, the
//! title a sidecar or the container gave it, and the game or app it came from —
//! plus the name of the card it lands in, so searching a session's own title
//! keeps the takes that made it. Everything here is a predicate: the core decides
//! what matches, the window decides what to draw.

use crate::apps::AppGroup;
use crate::model::{Recording, Session};

/// A query typed into the library's search field. Whitespace splits it into
/// terms and every term has to match, in any field, so "apex finals" finds a take
/// whose app is Apex Legends and whose sidecar title says finals. Order and case
/// do not matter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    terms: Vec<String>,
}

impl Query {
    pub fn new(raw: &str) -> Self {
        Self { terms: raw.split_whitespace().map(str::to_lowercase).collect() }
    }

    /// Whether the field is empty, in which case everything matches.
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// Whether a take answers the query on its own.
    pub fn matches_recording(&self, recording: &Recording) -> bool {
        if self.is_empty() {
            return true;
        }
        let container_title = recording.media.as_ref().and_then(|media| media.title.as_deref());
        self.terms.iter().all(|term| {
            contains_ignore_case(&recording.file_name, term)
                || recording.title.as_deref().is_some_and(|title| contains_ignore_case(title, term))
                || recording.app.as_deref().is_some_and(|app| contains_ignore_case(app, term))
                || container_title.is_some_and(|title| contains_ignore_case(title, term))
        })
    }

    /// Whether a session's own title answers the query. Such a session keeps all
    /// of its takes: searching a session name should show the session, not a card
    /// stripped of the takes that made it.
    pub fn session_matches_name(&self, session: &Session) -> bool {
        if self.is_empty() {
            return true;
        }
        self.terms.iter().all(|term| session.title.as_deref().is_some_and(|title| contains_ignore_case(title, term)))
    }

    /// The same rule for a game or app card.
    pub fn group_matches_name(&self, group: &AppGroup) -> bool {
        if self.is_empty() {
            return true;
        }
        self.terms.iter().all(|term| contains_ignore_case(&group.name, term))
    }

    /// Whether a session card survives at all.
    pub fn matches_session(&self, session: &Session) -> bool {
        self.session_matches_name(session) || session.recordings.iter().any(|recording| self.matches_recording(recording))
    }

    /// Whether a game or app card survives at all.
    pub fn matches_group(&self, group: &AppGroup) -> bool {
        self.group_matches_name(group) || group.recordings.iter().any(|recording| self.matches_recording(recording))
    }

    /// The takes one session card draws, in capture order: all of them when the
    /// session's own title answered the query, and otherwise the takes that did.
    /// The list draws exactly this, and the counts below count exactly this, so a
    /// card can never show one thing and count another.
    pub fn shown_in_session<'a>(&self, session: &'a Session) -> Vec<&'a Recording> {
        let whole = self.session_matches_name(session);
        session.recordings.iter().filter(|recording| whole || self.matches_recording(recording)).collect()
    }

    /// The same rule for a game or app card.
    pub fn shown_in_group<'a>(&self, group: &'a AppGroup) -> Vec<&'a Recording> {
        let whole = self.group_matches_name(group);
        group.recordings.iter().filter(|recording| whole || self.matches_recording(recording)).collect()
    }

    /// How many takes a session view built from `sessions` would show.
    pub fn shown_in_sessions(&self, sessions: &[Session]) -> usize {
        sessions.iter().map(|session| self.shown_in_session(session).len()).sum()
    }

    /// The same count for the game or app view.
    pub fn shown_in_groups(&self, groups: &[AppGroup]) -> usize {
        groups.iter().map(|group| self.shown_in_group(group).len()).sum()
    }
}

/// `contains` with ASCII case folded away. Recorder file names, app names and
/// titles are ASCII in practice, and folding per comparison keeps a settled list
/// from building a lowercase copy of every field on every frame. A name whose
/// letters are not ASCII still matches when the query spells them the same way.
fn contains_ignore_case(field: &str, term: &str) -> bool {
    let haystack = field.as_bytes();
    let needle = term.as_bytes();
    !needle.is_empty() && needle.len() <= haystack.len() && haystack.windows(needle.len()).any(|window| window.eq_ignore_ascii_case(needle))
}
