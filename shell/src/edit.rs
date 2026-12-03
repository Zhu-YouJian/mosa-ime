//! Document mutations.  TSF only lets a text service modify a document inside
//! an edit session, so every composition change is wrapped in
//! [`ITfEditSession`]: synchronous (`TF_ES_SYNC`) while handling a key event,
//! asynchronous (`TF_ES_ASYNC`) for candidate-window clicks.

use std::mem::ManuallyDrop;
use std::sync::Arc;
use windows::core::{implement, Error, Interface, Result};
use windows::Win32::Foundation::{E_FAIL, FALSE, RECT};
use windows::Win32::UI::TextServices::{
    ITfCompositionSink, ITfContext, ITfContextComposition, ITfEditSession,
    ITfEditSession_Impl, TF_ANCHOR_START, TF_CONTEXT_EDIT_CONTEXT_FLAGS, TF_DEFAULT_SELECTION,
    TF_ES_ASYNC, TF_ES_READWRITE, TF_ES_SYNC, TF_SELECTION,
};

use crate::session::{Shared, ViewState};
use crate::util::to_wide;

pub enum EditOp {
    /// Start a composition and fill it with `text`.
    Start { text: String },
    /// Replace the composition text (used for every subsequent edit).
    SetText { text: String },
    /// Commit `text` and end the composition.
    Commit { text: String },
    /// Cancel the composition without committing anything.
    Cancel,
}

#[implement(ITfEditSession)]
pub struct EditSession {
    shared: Arc<Shared>,
    op: EditOp,
}

impl ITfEditSession_Impl for EditSession_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        match execute(&self.shared, &self.op, ec) {
            Ok(()) => Ok(()),
            Err(e) => {
                crate::dlog!("edit: session failed hr=0x{:08X} {e:?}", e.code().0 as u32);
                Err(e)
            }
        }
    }
}

/// Queue one edit.  `sync` must be used only from a key-event handler
/// (`TF_ES_SYNC` is rejected outside key processing).
pub fn apply(shared: &Arc<Shared>, op: EditOp, sync: bool) -> Result<()> {
    let (ctx, tid) = {
        let ui = shared.lock_ui();
        (ui.context.clone(), ui.client_id)
    };
    let Some(ctx) = ctx else {
        return Err(Error::from_hresult(E_FAIL));
    };
    let session: ITfEditSession = EditSession {
        shared: Arc::clone(shared),
        op,
    }
    .into();
    let flags = if sync {
        TF_CONTEXT_EDIT_CONTEXT_FLAGS(TF_ES_SYNC.0 | TF_ES_READWRITE.0)
    } else {
        TF_CONTEXT_EDIT_CONTEXT_FLAGS(TF_ES_ASYNC.0 | TF_ES_READWRITE.0)
    };
    let hr = unsafe { ctx.RequestEditSession(tid, &session, flags) }?;
    if sync {
        hr.ok()?;
    }
    Ok(())
}

fn execute(shared: &Arc<Shared>, op: &EditOp, ec: u32) -> Result<()> {
    match op {
        EditOp::Start { text } => start(shared, text, ec),
        EditOp::SetText { text } => set_text(shared, text, ec),
        EditOp::Commit { text } => commit(shared, text, ec),
        EditOp::Cancel => cancel(shared, ec),
    }
}

fn start(shared: &Arc<Shared>, text: &str, ec: u32) -> Result<()> {
    let (ctx, sink) = {
        let ui = shared.lock_ui();
        (ui.context.clone(), crate::com::composition_sink(shared).ok())
    };
    let ctx = ctx.ok_or_else(|| Error::from_hresult(E_FAIL))?;
    let sink: ITfCompositionSink = sink.ok_or_else(|| Error::from_hresult(E_FAIL))?;
    let composition_host: ITfContextComposition = ctx.cast()?;

    let mut selection = [TF_SELECTION::default()];
    let mut fetched = 0u32;
    unsafe { ctx.GetSelection(ec, TF_DEFAULT_SELECTION, &mut selection, &mut fetched)? };
    if fetched == 0 {
        return Err(Error::from_hresult(E_FAIL));
    }
    // GetSelection hands us a reference; take ownership so it is released once.
    let range = unsafe { ManuallyDrop::take(&mut selection[0].range) }
        .ok_or_else(|| Error::from_hresult(E_FAIL))?;
    unsafe { range.Collapse(ec, TF_ANCHOR_START)? };
    let composition = unsafe { composition_host.StartComposition(ec, &range, &sink)? };

    let comp_range = unsafe { composition.GetRange() }?;
    unsafe { comp_range.SetText(ec, 0, &to_wide(text))? };

    {
        let mut ui = shared.lock_ui();
        ui.comp = Some(composition);
        ui.keys.active = true;
    }
    update_window(shared, &ctx, ec);
    Ok(())
}

fn set_text(shared: &Arc<Shared>, text: &str, ec: u32) -> Result<()> {
    let (ctx, comp) = {
        let ui = shared.lock_ui();
        (ui.context.clone(), ui.comp.clone())
    };
    let ctx = ctx.ok_or_else(|| Error::from_hresult(E_FAIL))?;
    let Some(comp) = comp else {
        return Err(Error::from_hresult(E_FAIL));
    };
    let range = unsafe { comp.GetRange() }?;
    unsafe { range.SetText(ec, 0, &to_wide(text))? };
    update_window(shared, &ctx, ec);
    Ok(())
}

fn commit(shared: &Arc<Shared>, text: &str, ec: u32) -> Result<()> {
    let comp = {
        let mut ui = shared.lock_ui();
        ui.comp.take()
    };
    if let Some(comp) = comp {
        if let Ok(range) = unsafe { comp.GetRange() } {
            let _ = unsafe { range.SetText(ec, 0, &to_wide(text)) };
        }
        let _ = unsafe { comp.EndComposition(ec) };
    }
    finish(shared);
    shared.engine.select(text);
    Ok(())
}

fn cancel(shared: &Arc<Shared>, ec: u32) -> Result<()> {
    let comp = {
        let mut ui = shared.lock_ui();
        ui.comp.take()
    };
    if let Some(comp) = comp {
        if let Ok(range) = unsafe { comp.GetRange() } {
            let _ = unsafe { range.SetText(ec, 0, &[] as &[u16]) };
        }
        let _ = unsafe { comp.EndComposition(ec) };
    }
    finish(shared);
    Ok(())
}

/// Immediate best-effort cancel used when TSF is tearing the context down
/// (focus loss / Deactivate) and no edit session can be requested any more.
pub fn cancel_immediate(shared: &Arc<Shared>) {
    let composition = {
        let mut ui = shared.lock_ui();
        ui.comp.take()
    };
    if let Some(comp) = composition {
        if let Ok(range) = unsafe { comp.GetRange() } {
            let _ = unsafe { range.SetText(0, 0, &[] as &[u16]) };
        }
        let _ = unsafe { comp.EndComposition(0) };
    }
    finish(shared);
}

fn finish(shared: &Arc<Shared>) {
    let mut ui = shared.lock_ui();
    ui.keys.reset();
    if let Some(window) = ui.window.as_ref() {
        window.hide();
    }
}

/// Public entry for a candidate-window click: commit outside of key processing.
pub fn commit_word(shared: &Arc<Shared>, word: &str) {
    crate::dlog!("commit_word: {word}");
    {
        let mut ui = shared.lock_ui();
        ui.keys.reset();
        if let Some(window) = ui.window.as_ref() {
            window.hide();
        }
    }
    if let Err(e) = apply(shared, EditOp::Commit { text: word.to_string() }, false) {
        crate::dlog!("commit_word: apply failed {e:?}");
        cancel_immediate(shared);
    }
}

/// Repaint + reposition the candidate window at the caret.
fn update_window(shared: &Arc<Shared>, ctx: &ITfContext, ec: u32) {
    let ui = shared.lock_ui();
    let Some(window) = ui.window.as_ref() else {
        return;
    };
    if !ui.keys.active || ui.keys.candidates.is_empty() {
        window.hide();
        return;
    }
    *shared.lock_view() = ViewState::from_keys(&ui.keys);
    let Some(comp) = ui.comp.as_ref() else {
        window.hide();
        return;
    };
    let Ok(range) = (unsafe { comp.GetRange() }) else {
        window.hide();
        return;
    };
    let mut anchor = RECT::default();
    if let Ok(view) = unsafe { ctx.GetActiveView() } {
        let mut clipped = FALSE;
        if unsafe { view.GetTextExt(ec, &range, &mut anchor, &mut clipped) }.is_err() {
            anchor = RECT::default();
        }
    }
    if anchor.right == 0 && anchor.bottom == 0 {
        // No usable caret rectangle; still show at a sane default position.
        anchor = RECT {
            left: 200,
            top: 200,
            right: 200,
            bottom: 200,
        };
    }
    let hwnd = window.hwnd();
    drop(ui);
    let window = crate::candidate::CandidateWindow { hwnd };
    window.show_at(shared, anchor);
}
