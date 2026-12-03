//! Shared session state between the TSF callbacks, the candidate window and the
//! edit sessions.
//!
//! Threading contract: every field of [`UiState`] that holds a COM pointer is
//! touched exclusively on the apartment (UI) thread that activated the text
//! service; the `Mutex` only exists because `#[implement]` requires the object
//! to be `Send + Sync` and to serialise the (single-threaded) callbacks.  The
//! engine thread never reaches into [`UiState`].

use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex, MutexGuard};
use windows::Win32::UI::TextServices::{ITfComposition, ITfContext, ITfSource, ITfThreadMgr};

use crate::candidate::CandidateWindow;
use crate::engine::Engine;

pub const PAGE_SIZE: usize = 9;

#[derive(Clone, Debug)]
pub struct Candidate {
    pub word: String,
    pub score: i64,
}

#[derive(Default)]
pub struct KeyState {
    /// A TSF composition is currently displayed.
    pub active: bool,
    /// Raw pinyin, including `'` separators.
    pub raw: String,
    pub candidates: Vec<Candidate>,
    /// Index into `candidates` (0-based across all pages).
    pub selected: usize,
    pub page: usize,
}

impl KeyState {
    /// What is shown inside the TSF composition: raw string without `'`.
    pub fn display(&self) -> String {
        self.raw.chars().filter(|c| *c != '\'').collect()
    }

    pub fn reset(&mut self) {
        self.active = false;
        self.raw.clear();
        self.candidates.clear();
        self.selected = 0;
        self.page = 0;
    }

    pub fn page_start(&self) -> usize {
        self.page * PAGE_SIZE
    }

    pub fn page_items(&self) -> &[Candidate] {
        let start = self.page_start();
        if start >= self.candidates.len() {
            return &[];
        }
        let end = (start + PAGE_SIZE).min(self.candidates.len());
        &self.candidates[start..end]
    }

    pub fn current(&self) -> Option<&Candidate> {
        self.candidates.get(self.selected)
    }

    /// Keep `page`/`selected` inside bounds and on the same page.
    pub fn normalize(&mut self) {
        if self.candidates.is_empty() {
            self.selected = 0;
            self.page = 0;
            return;
        }
        self.selected = self.selected.min(self.candidates.len() - 1);
        let pages = self.candidates.len().div_ceil(PAGE_SIZE);
        self.page = self.page.min(pages.saturating_sub(1));
    }
}

pub struct UiState {
    pub thread_mgr: Option<ITfThreadMgr>,
    pub client_id: u32,
    pub source: Option<ITfSource>,
    pub sink_cookie: u32,
    pub key_advised: bool,
    /// Context of the most recent key event.
    pub context: Option<ITfContext>,
    pub comp: Option<ITfComposition>,
    pub keys: KeyState,
    pub window: Option<CandidateWindow>,
}

// SAFETY: `UiState` is only ever accessed from the thread that created the text
// service object (TSF is apartment-threaded and calls an in-proc TIP on the
// thread that activated it).  The mutex therefore serialises callbacks of that
// single thread; no COM pointer is ever used from another thread.
unsafe impl Send for UiState {}

impl UiState {
    pub fn new() -> Self {
        Self {
            thread_mgr: None,
            client_id: 0,
            source: None,
            sink_cookie: 0,
            key_advised: false,
            context: None,
            comp: None,
            keys: KeyState::default(),
            window: None,
        }
    }
}

#[derive(Default)]
pub struct ViewState {
    pub candidates: Vec<Candidate>,
    pub selected: usize,
    pub page: usize,
}

impl ViewState {
    pub fn from_keys(keys: &KeyState) -> Self {
        Self {
            candidates: keys.candidates.clone(),
            selected: keys.selected,
            page: keys.page,
        }
    }
}

/// Raw `IUnknown*` of the text service object itself.  The object implements all
/// TSF sink interfaces, so it can be advised as its own sink (TSF expects the
/// sink to be the same COM identity as the TIP).  Non-owning: the object is kept
/// alive by TSF and by [`crate::com::IUnknownHolder`].
pub struct SelfPointer(pub AtomicUsize);

pub struct Shared {
    pub root: PathBuf,
    pub engine: Arc<Engine>,
    pub ui: Mutex<UiState>,
    pub view: Mutex<ViewState>,
    pub self_pointer: SelfPointer,
}

impl Shared {
    pub fn new(root: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            engine: Engine::new(root.clone()),
            root,
            ui: Mutex::new(UiState::new()),
            view: Mutex::new(ViewState::default()),
            self_pointer: SelfPointer(AtomicUsize::new(0)),
        })
    }

    pub fn lock_ui(&self) -> MutexGuard<'_, UiState> {
        self.ui.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn lock_view(&self) -> MutexGuard<'_, ViewState> {
        self.view.lock().unwrap_or_else(|e| e.into_inner())
    }
}
