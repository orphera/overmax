//! Runtime hub: distributes each detection output to record storage and observers.
//!
//! Ordering invariants (docs/decisions/data_and_sync.md, 2026-10-28):
//! - the result-screen record snapshot is taken before the verified play is stored,
//!   so PB is judged against the record from before this play;
//! - `PlayVerified` is published regardless of whether the DB commit succeeded.
//!
//! The commit chain runs first in a fixed order; observers then read the result and
//! must not depend on each other's order.

use overmax_core::{GameSessionState, RecordKey, RecordValue, VerifiedPlayEvent};
use overmax_data::{RecordManager, VArchiveDB};
use std::collections::HashMap;
use std::sync::Arc;

/// Result of applying one detection output, handed to every observer.
pub struct RuntimeUpdate<'a> {
    pub state: &'a GameSessionState,
    pub event: Option<VerifiedPlayEvent>,
    /// The event improved on the record captured at result-screen entry.
    pub is_pb: bool,
    /// How storing the event went (`None` when there was no event).
    pub commit: Option<RecordCommit>,
    /// Passed per update because the app swaps the song DB on cache updates.
    pub varchive_db: &'a VArchiveDB,
}

/// Read-only consumer of runtime updates (IPC, external tools, ...).
pub trait RuntimeObserver: Send {
    fn on_update(&mut self, update: &RuntimeUpdate<'_>);
}

/// Commit chain step 1: remembers the records from before this result screen and judges PB.
#[derive(Default)]
struct SessionTracker {
    /// 결과창에서 패턴마다 처음 봤을 때의 기록. 잘못 읽은 패턴이 섞여도 서로 상관없다.
    before: HashMap<RecordKey, RecordValue>,
}

impl SessionTracker {
    /// 결과창을 벗어나면 비운다. 잠시 못 본 것(`suspended`)은 벗어난 것이 아니다.
    fn observe(&mut self, state: &GameSessionState, suspended: bool, records: &RecordManager) {
        if !state.scene.is_result() {
            if !suspended {
                self.before.clear();
            }
            return;
        }
        if let Some(key) = record_key(state) {
            self.before.entry(key).or_insert_with(|| {
                let rates = records.get_rate_map(&[key.0]);
                rates.get(&key).copied().unwrap_or((0.0, false))
            });
        }
    }

    /// 결과창에 들어올 때의 기록보다 올랐는지.
    fn is_pb(&self, event: &VerifiedPlayEvent) -> bool {
        self.before
            .get(&event.record_key())
            .is_some_and(|(rate, _)| event.rate > *rate)
    }
}

fn record_key(state: &GameSessionState) -> Option<RecordKey> {
    let ctx = state.context.as_ref()?;
    Some((ctx.song_id, ctx.mode, ctx.diff))
}

/// Outcome of storing one verified play.
#[derive(Clone, Debug, PartialEq)]
pub enum RecordCommit {
    /// The stored record changed (new, improved, or a stale record was removed).
    Updated,
    /// Nothing to change (not an improvement, or no record to remove).
    Unchanged,
    /// Storing failed (DB not ready, SQLite error).
    Failed(String),
}

/// Commit chain step 2: stores the verified play.
fn commit_record(record_manager: &RecordManager, event: &VerifiedPlayEvent) -> RecordCommit {
    match record_manager.try_handle_verified_play(event) {
        Ok(true) => RecordCommit::Updated,
        Ok(false) => RecordCommit::Unchanged,
        Err(error) => RecordCommit::Failed(error),
    }
}

pub struct Runtime {
    record_manager: Arc<RecordManager>,
    session: SessionTracker,
    observers: Vec<Box<dyn RuntimeObserver>>,
}

impl Runtime {
    pub fn new(record_manager: Arc<RecordManager>) -> Self {
        Self {
            record_manager,
            session: SessionTracker::default(),
            observers: Vec::new(),
        }
    }

    pub fn with_observer(mut self, observer: Box<dyn RuntimeObserver>) -> Self {
        self.observers.push(observer);
        self
    }

    /// Record of the pattern in `state` from before this result screen.
    pub fn record_before_result(&self, state: &GameSessionState) -> Option<RecordValue> {
        self.session.before.get(&record_key(state)?).copied()
    }

    /// Applies one detection output. Returns the event with its storage outcome, if any.
    /// `suspended`: the screen could not be seen for a moment, which is not leaving it.
    pub fn on_detection(
        &mut self,
        state: &GameSessionState,
        event: Option<&VerifiedPlayEvent>,
        suspended: bool,
        varchive_db: &VArchiveDB,
    ) -> Option<(VerifiedPlayEvent, RecordCommit)> {
        self.session.observe(state, suspended, &self.record_manager);
        let is_pb = event.is_some_and(|event| self.session.is_pb(event));
        let commit = event.map(|event| commit_record(&self.record_manager, event));

        let update = RuntimeUpdate {
            state,
            event: event.copied(),
            is_pb,
            commit,
            varchive_db,
        };
        for observer in &mut self.observers {
            observer.on_update(&update);
        }
        update.event.zip(update.commit)
    }
}

#[cfg(test)]
mod tests {
    use super::{RecordCommit, Runtime, RuntimeObserver, RuntimeUpdate};
    use overmax_core::{
        Difficulty, GameSessionState, Mode, PlayContext, SceneType, VerifiedPlayEvent,
    };
    use overmax_data::{RecordDB, RecordManager, VArchiveDB};
    use std::sync::{Arc, Mutex};

    struct Recorder(Arc<Mutex<Vec<(bool, bool)>>>);

    impl RuntimeObserver for Recorder {
        fn on_update(&mut self, update: &RuntimeUpdate<'_>) {
            if update.event.is_some() {
                self.0
                    .lock()
                    .unwrap()
                    .push((update.is_pb, update.commit == Some(RecordCommit::Updated)));
            }
        }
    }

    fn result_state(rate: f32) -> (GameSessionState, VerifiedPlayEvent) {
        let ctx = PlayContext {
            song_id: 77,
            mode: Mode::B4,
            diff: Difficulty::SC,
            rate,
            is_max_combo: false,
        };
        let state = GameSessionState {
            scene: SceneType::ResultFreestyle,
            context: Some(ctx),
            is_stable: true,
            is_fullscreen: true,
        };
        let event = VerifiedPlayEvent {
            song_id: 77,
            mode: Mode::B4,
            diff: Difficulty::SC,
            rate,
            is_max_combo: false,
            is_result_screen: true,
        };
        (state, event)
    }

    #[test]
    fn pb_is_judged_against_record_from_before_the_commit() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = RecordDB::new(dir.path().join("record.db"), Some("765611"));
        assert!(db.initialize());
        let manager = Arc::new(RecordManager::new(Arc::new(db)));
        manager
            .try_upsert(77, Mode::B4, Difficulty::SC, 90.0, false, false)
            .unwrap();

        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut runtime =
            Runtime::new(manager.clone()).with_observer(Box::new(Recorder(seen.clone())));
        let songs = VArchiveDB::new();

        let (state, event) = result_state(95.0);
        assert_eq!(
            runtime.on_detection(&state, Some(&event), false, &songs),
            Some((event, RecordCommit::Updated))
        );
        assert_eq!(runtime.record_before_result(&state), Some((90.0, false)));
        // 같은 결과창에서 다시 들어온 이벤트도 진입 시점 기록(90%) 기준으로 PB다.
        assert_eq!(
            runtime.on_detection(&state, Some(&event), false, &songs),
            Some((event, RecordCommit::Unchanged))
        );

        assert_eq!(*seen.lock().unwrap(), vec![(true, true), (true, false)]);
    }

    #[test]
    fn record_before_the_result_survives_a_pause_but_not_leaving() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = RecordDB::new(dir.path().join("record.db"), Some("765611"));
        assert!(db.initialize());
        let manager = Arc::new(RecordManager::new(Arc::new(db)));
        for (diff, rate) in [(Difficulty::SC, 90.0), (Difficulty::HD, 99.0)] {
            manager
                .try_upsert(77, Mode::B4, diff, rate, false, false)
                .unwrap();
        }
        let mut runtime = Runtime::new(manager);
        let songs = VArchiveDB::new();
        let (state, event) = result_state(95.0);
        let away = GameSessionState::detecting();

        // 첫 프레임에 난이도를 잘못 읽었다.
        let mut misread = state.clone();
        misread.is_stable = false;
        misread.context.as_mut().unwrap().diff = Difficulty::HD;
        runtime.on_detection(&misread, None, false, &songs);

        runtime.on_detection(&state, Some(&event), false, &songs);
        runtime.on_detection(&away, None, true, &songs);
        runtime.on_detection(&state, None, false, &songs);
        assert_eq!(runtime.record_before_result(&state), Some((90.0, false)));

        // 플레이 화면을 알아보지 못해도 떠난 것은 안다.
        runtime.on_detection(&away, None, false, &songs);
        runtime.on_detection(&state, None, false, &songs);
        assert_eq!(runtime.record_before_result(&state), Some((95.0, false)));
    }
}
